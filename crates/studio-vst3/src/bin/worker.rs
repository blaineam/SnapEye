//! The plugin worker: runs one VST3 plugin so the engine never has to. If the plugin crashes,
//! this process dies and the engine bypasses the plugin; if the engine dies, stdin closes and this
//! process exits.
//!
//! `studio-vst3-worker run <binary> <class id> <rate> <max block> <shared memory file>`
//! `studio-vst3-worker scan <binary>` prints one `id<TAB>name<TAB>vendor` line per class.

use std::fs::OpenOptions;
use std::io::{stdin, stdout};
use std::path::Path;
use std::sync::Arc;

use memmap2::MmapMut;
use studio_vst3::proto::*;
use studio_vst3::scan::parse_class_id;
use studio_vst3::{Instance, Module};

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn SetErrorMode(mode: u32) -> u32;
}

#[cfg(all(unix, target_pointer_width = "64"))]
#[repr(C)]
struct RLimit {
    cur: u64,
    max: u64,
}

#[cfg(all(unix, target_pointer_width = "64"))]
extern "C" {
    fn setrlimit(resource: i32, limit: *const RLimit) -> i32;
}

fn main() {
    // A plugin that crashes takes only this process down, quickly and silently: no "has stopped
    // working" box on stage, and no waiting for the system's crash report before the engine learns
    // that the worker is gone.
    #[cfg(windows)]
    // SAFETY: SetErrorMode takes a flag set and has no preconditions.
    unsafe {
        const SEM_FAILCRITICALERRORS: u32 = 0x1;
        const SEM_NOGPFAULTERRORBOX: u32 = 0x2;
        const SEM_NOOPENFILEERRORBOX: u32 = 0x8000;
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX);
    }
    // The same on Unix: no core dump. A system that pipes dumps to a crash reporter keeps a dying
    // process alive for seconds, so the engine saw a silent worker (a "hang") instead of a crash.
    #[cfg(all(unix, target_pointer_width = "64"))]
    // SAFETY: setrlimit reads one initialised struct; resource 4 is RLIMIT_CORE on Linux and macOS.
    unsafe {
        const RLIMIT_CORE: i32 = 4;
        setrlimit(RLIMIT_CORE, &RLimit { cur: 0, max: 0 });
    }
    let args: Vec<String> = std::env::args().collect();
    let code = match args.get(1).map(String::as_str) {
        Some("scan") if args.len() == 3 => scan(&args[2]),
        Some("run") if args.len() == 7 => run(&args[2..]),
        _ => {
            eprintln!("usage: studio-vst3-worker run <binary> <class id> <rate> <max block> <shm> | scan <binary>");
            2
        }
    };
    std::process::exit(code);
}

fn scan(binary: &str) -> i32 {
    match Module::load(Path::new(binary)) {
        Ok(m) => {
            for c in m.classes() {
                println!("{}\t{}\t{}", c.id, c.name, c.vendor);
            }
            0
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

fn run(a: &[String]) -> i32 {
    let mut out = stdout().lock();
    let setup = || -> Result<(Instance, MmapMut, usize), String> {
        let cid = parse_class_id(&a[1]).ok_or("bad class id")?;
        let rate: u32 = a[2].parse().map_err(|_| "bad rate")?;
        let max: usize = a[3].parse().map_err(|_| "bad block size")?;
        let f = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&a[4])
            .map_err(|e| e.to_string())?;
        let map = unsafe { MmapMut::map_mut(&f) }.map_err(|e| e.to_string())?;
        if map.len() < shm_len(max) {
            return Err("shared memory is too small".into());
        }
        let module = Arc::new(Module::load(Path::new(&a[0])).map_err(|e| e.to_string())?);
        let inst = Instance::new(module, &cid, rate, max).map_err(|e| e.to_string())?;
        Ok((inst, map, max))
    };
    let (mut inst, mut map, max) = match setup() {
        Ok(x) => x,
        Err(e) => {
            let _ = send(&mut out, ERR, e.as_bytes());
            return 1;
        }
    };
    let _ = send(&mut out, READY, &inst.latency_samples().to_le_bytes());
    let mut block = vec![0.0f32; max];
    // Messages arrive on a reader thread so this (main) thread can also run the window system
    // between them: AppKit editors must live on the main thread and keep painting.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut inp = stdin().lock();
        while let Ok(m) = recv(&mut inp) {
            if tx.send(m).is_err() {
                break;
            }
        }
        // dropping `tx` tells the main thread the engine went away
    });
    #[cfg(target_os = "macos")]
    let mut win: Option<studio_plugin_window::EditorWindow> = None;
    loop {
        let (tag, payload) = match rx.recv_timeout(std::time::Duration::from_millis(15)) {
            Ok(m) => m,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                #[cfg(target_os = "macos")]
                if let Some(w) = &win {
                    w.pump(std::time::Duration::from_millis(1));
                    // follow the plug-in's own resize requests
                    if let Some((nw, nh)) = inst.take_resize_request() {
                        w.resize_client(nw, nh);
                        inst.editor_resized(nw, nh);
                    }
                }
                continue;
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return 0, // the engine went away
        };
        match tag {
            PROCESS => {
                let n = u32::from_le_bytes(payload[..4].try_into().unwrap_or([0; 4])) as usize;
                if n > max {
                    let _ = send(&mut out, ERR, b"block larger than the shared buffer");
                    continue;
                }
                for (i, s) in block[..n].iter_mut().enumerate() {
                    *s = f32::from_le_bytes(map[i * 4..i * 4 + 4].try_into().unwrap());
                }
                match inst.process(&mut block[..n]) {
                    Ok(()) => {
                        let base = max * 4;
                        for (i, s) in block[..n].iter().enumerate() {
                            map[base + i * 4..base + i * 4 + 4].copy_from_slice(&s.to_le_bytes());
                        }
                        let _ = send(&mut out, OK, &inst.latency_samples().to_le_bytes());
                    }
                    Err(e) => {
                        let _ = send(&mut out, ERR, e.to_string().as_bytes());
                    }
                }
            }
            GET_STATE => match inst.save_state() {
                Ok(s) => {
                    let _ = send(&mut out, DATA, &s);
                }
                Err(e) => {
                    let _ = send(&mut out, ERR, e.to_string().as_bytes());
                }
            },
            SET_STATE => match inst.load_state(&payload) {
                Ok(()) => {
                    let _ = send(&mut out, OK, &inst.latency_samples().to_le_bytes());
                }
                Err(e) => {
                    let _ = send(&mut out, ERR, e.to_string().as_bytes());
                }
            },
            LIST_PARAMS => {
                let mut b = vec![];
                for p in inst.parameters() {
                    b.extend(encode_param(p.id, p.default, p.steps, &p.name));
                }
                let _ = send(&mut out, DATA, &b);
            }
            SET_PARAM if payload.len() >= 12 => {
                let id = u32::from_le_bytes(payload[0..4].try_into().unwrap());
                let v = f64::from_le_bytes(payload[4..12].try_into().unwrap());
                inst.set_param(id, v);
                let _ = send(&mut out, OK, &[]);
            }
            GET_PARAM if payload.len() >= 4 => {
                let id = u32::from_le_bytes(payload[0..4].try_into().unwrap());
                match inst.param(id) {
                    Some(v) => {
                        let _ = send(&mut out, DATA, &v.to_le_bytes());
                    }
                    None => {
                        let _ = send(&mut out, ERR, b"no such parameter");
                    }
                }
            }
            OPEN_EDITOR if payload.len() >= 8 => {
                let parent = u64::from_le_bytes(payload[0..8].try_into().unwrap());
                #[cfg(target_os = "macos")]
                let parent = if parent == OWN_WINDOW {
                    match studio_plugin_window::EditorWindow::create("Plug-in", 100, 100) {
                        Ok(w) => {
                            let h = w.handle();
                            win = Some(w);
                            h
                        }
                        Err(e) => {
                            let _ = send(&mut out, ERR, e.as_bytes());
                            continue;
                        }
                    }
                } else {
                    parent
                };
                match inst.open_editor(parent) {
                    Ok((w, h)) => {
                        #[cfg(target_os = "macos")]
                        if let Some(win) = &win {
                            win.resize_client(w, h);
                        }
                        let mut b = w.to_le_bytes().to_vec();
                        b.extend(h.to_le_bytes());
                        let _ = send(&mut out, DATA, &b);
                    }
                    Err(e) => {
                        #[cfg(target_os = "macos")]
                        {
                            win = None;
                        }
                        let _ = send(&mut out, ERR, e.to_string().as_bytes());
                    }
                }
            }
            SET_WINDOW if payload.len() >= 9 => {
                #[cfg(target_os = "macos")]
                if let Some(w) = &win {
                    let x = i32::from_le_bytes(payload[1..5].try_into().unwrap());
                    let y = i32::from_le_bytes(payload[5..9].try_into().unwrap());
                    w.move_to(x, y);
                    w.set_visible(payload[0] != 0);
                }
                let _ = send(&mut out, OK, &[]);
            }
            WINDOW_INFO => {
                #[allow(unused_mut)]
                let mut b = vec![0u8; 18];
                #[cfg(target_os = "macos")]
                if let Some(w) = &win {
                    b[0] = w.is_visible() as u8;
                    let (cw, ch) = w.client_size();
                    b[1..5].copy_from_slice(&cw.to_le_bytes());
                    b[5..9].copy_from_slice(&ch.to_le_bytes());
                    let (kw, kh) = w.child_size().unwrap_or((0, 0));
                    b[9..13].copy_from_slice(&kw.to_le_bytes());
                    b[13..17].copy_from_slice(&kh.to_le_bytes());
                    b[17] = w.child_has_painted_layer() as u8;
                }
                let _ = send(&mut out, DATA, &b);
            }
            POLL_RESIZE => match inst.take_resize_request() {
                Some((w, h)) => {
                    let mut b = w.to_le_bytes().to_vec();
                    b.extend(h.to_le_bytes());
                    let _ = send(&mut out, DATA, &b);
                }
                None => {
                    let _ = send(&mut out, OK, &[]);
                }
            },
            EDITOR_SIZE if payload.len() >= 8 => {
                let w = u32::from_le_bytes(payload[0..4].try_into().unwrap());
                let h = u32::from_le_bytes(payload[4..8].try_into().unwrap());
                inst.editor_resized(w, h);
                let _ = send(&mut out, OK, &[]);
            }
            CLOSE_EDITOR => {
                inst.close_editor();
                #[cfg(target_os = "macos")]
                {
                    win = None;
                }
                let _ = send(&mut out, OK, &[]);
            }
            QUIT => return 0,
            _ => {}
        }
    }
}
