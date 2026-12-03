//! Global hotkeys on X11: passive key grabs on the root window, on a thread of their own.

use crate::{keysyms, linux::Listener};
use snapeye_core::{hotkey::Hotkey, Error, Result};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::Duration,
};
use x11rb::{
    connection::Connection,
    protocol::{
        xproto::{ConnectionExt as _, GrabMode, KeyButMask, ModMask},
        Event,
    },
};

const NUM_LOCK: u16 = 0x10; // Mod2
const CAPS_LOCK: u16 = 0x02;

fn modifier_mask(h: &Hotkey) -> u16 {
    let mut m = 0u16;
    if h.mods.ctrl {
        m |= u16::from(ModMask::CONTROL);
    }
    if h.mods.shift {
        m |= u16::from(ModMask::SHIFT);
    }
    if h.mods.alt {
        m |= u16::from(ModMask::M1);
    }
    if h.mods.meta {
        m |= u16::from(ModMask::M4);
    }
    m
}

pub fn listen(bindings: &[(u32, Hotkey)]) -> Result<Listener> {
    let bindings = bindings.to_vec();
    let (event_tx, events) = mpsc::channel::<u32>();
    let (ready_tx, ready_rx) = mpsc::channel::<std::result::Result<(), String>>();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_thread = stop.clone();

    let thread = std::thread::spawn(move || {
        let x = match super::x11::X11::connect() {
            Ok(x) => x,
            Err(e) => return drop(ready_tx.send(Err(e.to_string()))),
        };
        let setup = x.conn.setup();
        let (min, max) = (setup.min_keycode, setup.max_keycode);
        let Some(map) = x
            .conn
            .get_keyboard_mapping(min, max - min + 1)
            .ok()
            .and_then(|c| c.reply().ok())
        else {
            return drop(ready_tx.send(Err("could not read the keyboard layout".into())));
        };
        let per = usize::from(map.keysyms_per_keycode);
        let keycode_for = |sym: u32| -> Option<u8> {
            (0..=(max - min)).find_map(|i| {
                let row = &map.keysyms[usize::from(i) * per..][..per];
                row.iter().take(2).any(|s| *s == sym).then_some(min + i)
            })
        };
        let mut table: Vec<(u8, u16, u32)> = Vec::new();
        for (id, hk) in &bindings {
            let Some(code) = keysyms::keysym(&hk.key).and_then(keycode_for) else {
                return drop(ready_tx.send(Err(format!("{hk}: this keyboard has no such key"))));
            };
            let base = modifier_mask(hk);
            for extra in [0, CAPS_LOCK, NUM_LOCK, CAPS_LOCK | NUM_LOCK] {
                let ok = x
                    .conn
                    .grab_key(
                        false,
                        x.root,
                        ModMask::from(base | extra),
                        code,
                        GrabMode::ASYNC,
                        GrabMode::ASYNC,
                    )
                    .ok()
                    .is_some_and(|c| c.check().is_ok());
                if !ok {
                    return drop(
                        ready_tx.send(Err(format!("{hk} is already used by another program"))),
                    );
                }
            }
            table.push((code, base, *id));
        }
        let _ = x.conn.flush();
        let _ = ready_tx.send(Ok(()));

        // X repeats a held key as release + press with the same timestamp; that is not a press.
        let mut last_release: Option<(u32, u8)> = None;
        while !stop_thread.load(Ordering::Relaxed) {
            match x.conn.poll_for_event() {
                Ok(Some(Event::KeyRelease(e))) => last_release = Some((e.time, e.detail)),
                Ok(Some(Event::KeyPress(e))) => {
                    if last_release == Some((e.time, e.detail)) {
                        continue;
                    }
                    let state = u16::from(e.state) & !(NUM_LOCK | CAPS_LOCK);
                    let state = state & !u16::from(KeyButMask::BUTTON1 | KeyButMask::BUTTON2);
                    if let Some((_, _, id)) = table
                        .iter()
                        .find(|(code, mods, _)| *code == e.detail && *mods == state)
                    {
                        if event_tx.send(*id).is_err() {
                            break;
                        }
                    }
                }
                Ok(Some(_)) => {}
                Ok(None) => std::thread::sleep(Duration::from_millis(15)),
                Err(_) => break,
            }
        }
    });

    match ready_rx.recv() {
        Ok(Ok(())) => Ok(Listener::new(events, move || {
            stop.store(true, Ordering::Relaxed);
            let _ = thread.join();
        })),
        Ok(Err(msg)) => {
            let _ = thread.join();
            Err(Error::Backend(msg))
        }
        Err(_) => Err(Error::Backend(
            "the hotkey thread stopped unexpectedly".into(),
        )),
    }
}
