//! Global hotkeys through `RegisterHotKey`, on a dedicated message-loop thread.

use crate::keys;
use snapeye_core::{hotkey::Hotkey, Error, Result};
use std::{
    sync::mpsc::{self, Receiver},
    thread::JoinHandle,
};
use windows::Win32::{
    Foundation::{LPARAM, WPARAM},
    System::Threading::GetCurrentThreadId,
    UI::{
        Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS},
        WindowsAndMessaging::{GetMessageW, PostThreadMessageW, MSG, WM_HOTKEY, WM_QUIT},
    },
};

/// Keeps the hotkeys registered; dropping it unregisters them.
pub struct Listener {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
    /// Ids of the bindings that fired, in order.
    pub events: Receiver<u32>,
}

impl Drop for Listener {
    fn drop(&mut self) {
        // SAFETY: posting WM_QUIT to a thread id is always safe; if the
        // thread has already ended the call simply fails.
        unsafe {
            let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Register every binding. Fails, naming the shortcut, if another program
/// already owns one of them.
pub fn listen(bindings: &[(u32, Hotkey)]) -> Result<Listener> {
    let bindings = bindings.to_vec();
    let (event_tx, events) = mpsc::channel::<u32>();
    let (ready_tx, ready_rx) = mpsc::channel::<std::result::Result<u32, String>>();

    let thread = std::thread::spawn(move || {
        let mut registered = Vec::new();
        for (id, hk) in &bindings {
            let Some((mods, vk)) = keys::registration(hk) else {
                let _ = ready_tx.send(Err(format!("{hk}: unsupported key")));
                return unregister(&registered);
            };
            // SAFETY: a null window handle registers the hotkey for this thread.
            let ok = unsafe { RegisterHotKey(None, *id as i32, HOT_KEY_MODIFIERS(mods), vk) };
            if ok.is_err() {
                let _ = ready_tx.send(Err(format!("{hk} is already used by another program")));
                return unregister(&registered);
            }
            registered.push(*id);
        }
        // SAFETY: no arguments.
        let _ = ready_tx.send(Ok(unsafe { GetCurrentThreadId() }));

        let mut msg = MSG::default();
        // SAFETY: standard message loop; GetMessageW returns 0 on WM_QUIT.
        while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
            if msg.message == WM_HOTKEY && event_tx.send(msg.wParam.0 as u32).is_err() {
                break;
            }
        }
        unregister(&registered);
    });

    match ready_rx.recv() {
        Ok(Ok(thread_id)) => Ok(Listener {
            thread_id,
            thread: Some(thread),
            events,
        }),
        Ok(Err(msg)) => {
            let _ = thread.join();
            Err(Error::Backend(msg))
        }
        Err(_) => Err(Error::Backend(
            "the hotkey thread stopped unexpectedly".into(),
        )),
    }
}

fn unregister(ids: &[u32]) {
    for id in ids {
        // SAFETY: unregistering an id registered on this thread.
        unsafe {
            let _ = UnregisterHotKey(None, *id as i32);
        }
    }
}
