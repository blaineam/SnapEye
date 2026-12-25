//! Cost of the camera and microphone path into the Studio engine, at the sizes the phone's capture rig asks for
//! (`CameraPlan.steps`: 720p at 30, three cameras, a microphone at 48 kHz in 1024-frame blocks, the shell reading the
//! program and preview pictures ten times a second). Run with
//! `cargo test -p studio-host-ffi --release --test heat_budget -- --ignored --nocapture`.
//! These are measurements, printed, never asserted: a time budget on a shared machine is an unreliable test. What is
//! asserted (in the lib's tests) is the output of the fused conversion against the plain reference.
#![allow(unsafe_code)]

use std::ffi::CString;
use std::time::Instant;
use studio_host_ffi::*;

fn call(h: *mut StudioHost, req: &str) -> serde_json::Value {
    let c = CString::new(req).unwrap();
    // SAFETY: h is live and c is NUL-terminated.
    let p = unsafe { snapeye_studio_dispatch(h, c.as_ptr()) };
    assert!(!p.is_null());
    // SAFETY: p came from dispatch, freed once.
    let v = serde_json::from_str(unsafe { std::ffi::CStr::from_ptr(p) }.to_str().unwrap()).unwrap();
    unsafe { snapeye_studio_string_free(p) };
    v
}

#[test]
#[ignore = "a measurement, run by hand"]
fn camera_and_mic_ingest_cost_at_the_capture_size() {
    let (w, hh, stride) = (1280usize, 720usize, 1280usize * 4 + 64);
    let secs: f64 = std::env::var("HEAT_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(8.0);
    let rotation: u32 = std::env::var("HEAT_ROT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(90);
    let read_pictures = std::env::var("HEAT_READ").map(|v| v != "0").unwrap_or(true);
    // `HEAT_OUT=2160` makes the program at 3840 by 2160, `HEAT_VIEW=2868` hands the screen a 2868-wide picture (the phone at full
    // detail), `HEAT_FULLPREV=1` is "Preview at full quality" (the program always drawn at the canvas, as before the light preview).
    if let Some(n) = std::env::var("HEAT_OUT")
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
    {
        snapeye_studio_set_output_size(n * 16 / 9, n);
    }
    if let Some(n) = std::env::var("HEAT_VIEW")
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
    {
        snapeye_studio_set_view_size(n, n * 9 / 16);
    }
    snapeye_studio_set_full_preview(i32::from(std::env::var("HEAT_FULLPREV").is_ok()));
    let h = snapeye_studio_new(std::ptr::null(), std::ptr::null());
    let ids = ["hx1", "hx2", "hx3"];
    for id in ids {
        let r = call(
            h,
            &format!(
                r#"{{"op":"press","id":"source_add","arg":{{"id":"{id}","name":"{id}","kind":"external"}}}}"#
            ),
        );
        assert_eq!(r["ok"], true, "{r}");
    }
    let mut bgra = vec![0u8; stride * hh];
    for (i, b) in bgra.iter_mut().enumerate() {
        *b = (i * 31 % 251) as u8;
    }
    let cids: Vec<CString> = ids.iter().map(|s| CString::new(*s).unwrap()).collect();
    // wait for the engine thread
    let mut up = false;
    for _ in 0..60 {
        // SAFETY: live host, NUL-terminated id, stride * hh readable bytes.
        if unsafe {
            snapeye_studio_source_frame_bgra_rotated(
                h,
                cids[0].as_ptr(),
                w as u32,
                hh as u32,
                stride,
                bgra.as_ptr(),
                1,
                rotation,
            )
        } == 1
        {
            up = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    if !up {
        eprintln!("no engine here");
        unsafe { snapeye_studio_free(h) };
        return;
    }

    if std::env::var("HEAT_AIR").is_ok() {
        for (press, arg) in [
            ("preview:hx1", "null"),
            ("cut", "null"),
            ("preview:hx2", "null"),
        ] {
            let r = call(
                h,
                &format!(r#"{{"op":"press","id":"{press}","arg":{arg}}}"#),
            );
            assert_eq!(r["ok"], true, "{press}: {r}");
        }
    }
    let feeding = std::env::var("HEAT_NOCAM").is_err();
    let hostp = h as usize;
    let start = Instant::now();
    // three cameras at 30 pictures a second, each on its own thread like the capture queues
    let mut threads = vec![];
    for (n, cid) in cids.iter().enumerate() {
        let cid = cid.clone();
        let bgra = bgra.clone();
        threads.push(std::thread::spawn(move || {
            let h = hostp as *mut StudioHost;
            let (mut total, mut count, mut worst) = (0f64, 0u32, 0f64);
            let mut next = Instant::now();
            while feeding && start.elapsed().as_secs_f64() < secs {
                // The Swift side makes a full copy of the buffer first (Data(bytes:count:)).
                let copy = bgra.clone();
                let t = Instant::now();
                // SAFETY: as above.
                unsafe {
                    snapeye_studio_source_frame_bgra_rotated(
                        h,
                        cid.as_ptr(),
                        w as u32,
                        hh as u32,
                        stride,
                        copy.as_ptr(),
                        1,
                        rotation,
                    )
                };
                let d = t.elapsed().as_secs_f64() * 1000.0;
                total += d;
                count += 1;
                worst = worst.max(d);
                next += std::time::Duration::from_micros(33_333);
                if let Some(s) = next.checked_duration_since(Instant::now()) {
                    std::thread::sleep(s);
                }
            }
            println!(
                "camera {n}: {count} pictures, mean {:.2} ms in the engine call, worst {:.2} ms",
                total / count.max(1) as f64,
                worst
            );
        }));
    }
    // a microphone: 1024-frame blocks at 48 kHz
    let mic = std::thread::spawn(move || {
        let h = hostp as *mut StudioHost;
        let id = CString::new("mic1").unwrap();
        let block = vec![0.1f32; 1024];
        let (mut total, mut count) = (0f64, 0u32);
        let mut next = Instant::now();
        while start.elapsed().as_secs_f64() < secs {
            let t = Instant::now();
            unsafe { snapeye_studio_feed_audio(h, id.as_ptr(), block.as_ptr(), block.len()) };
            total += t.elapsed().as_secs_f64() * 1000.0;
            count += 1;
            next += std::time::Duration::from_micros(21_333);
            if let Some(s) = next.checked_duration_since(Instant::now()) {
                std::thread::sleep(s);
            }
        }
        println!("mic: {count} blocks, mean {:.3} ms", total / count as f64);
    });
    // the shell's picture pump: program and preview at 10 Hz into an 1920 x 1080 buffer
    if read_pictures {
        let (mut total, mut count) = (0f64, 0u32);
        let mut next = Instant::now();
        while start.elapsed().as_secs_f64() < secs {
            let t = Instant::now();
            for preview in [0, 1] {
                let mut buf = vec![0u8; 1920 * 1080 * 4];
                let (mut ww, mut hh2) = (0u32, 0u32);
                unsafe {
                    snapeye_studio_frame(h, preview, &mut ww, &mut hh2, buf.as_mut_ptr(), buf.len())
                };
                let n = (ww as usize * hh2 as usize * 4).min(buf.len());
                let copy = buf[..n].to_vec(); // Data(buf.prefix(..))
                std::hint::black_box(&copy);
            }
            total += t.elapsed().as_secs_f64() * 1000.0;
            count += 1;
            next += std::time::Duration::from_millis(100);
            if let Some(s) = next.checked_duration_since(Instant::now()) {
                std::thread::sleep(s);
            }
        }
        println!(
            "pump: {count} turns, mean {:.2} ms for program+preview",
            total / count as f64
        );
    }
    while start.elapsed().as_secs_f64() < secs {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    for t in threads {
        t.join().unwrap();
    }
    mic.join().unwrap();
    unsafe { snapeye_studio_free(h) };
}

/// The engine's per-tick CPU work on pictures, at the sizes it meets: what one tick costs for three 720p sources and a
/// 1080p program. Printed in milliseconds per call.
#[test]
#[ignore = "a measurement, run by hand"]
fn engine_tick_picture_work() {
    use studio_video::frame::Frame;
    fn time(label: &str, n: u32, mut f: impl FnMut()) {
        f();
        let t = Instant::now();
        for _ in 0..n {
            f();
        }
        println!(
            "{label}: {:.3} ms",
            t.elapsed().as_secs_f64() * 1000.0 / n as f64
        );
    }
    let mk = |w: u32, h: u32| {
        let px: Vec<u8> = (0..w as usize * h as usize * 4)
            .map(|i| (i * 31 % 251) as u8)
            .collect();
        Frame::new(w, h, px, 0)
    };
    let cam = mk(1280, 720);
    let program = mk(1920, 1080);
    time(
        "thumb_of 1280x720 -> 160x90 (per source, per tick)",
        30,
        || {
            std::hint::black_box(studio_video::engine::thumb_of(&cam, 160, 90));
        },
    );
    time(
        "Frame::scaled 1920x1080 -> 640x360 (program view, per tick)",
        30,
        || {
            std::hint::black_box(program.scaled(640, 360));
        },
    );
    // the Swift side's ingest, stage by stage, for one 1280x720 picture turned 90 degrees
    let bgra: Vec<u8> = (0..1280usize * 720 * 4)
        .map(|i| (i * 7 % 251) as u8)
        .collect();
    time(
        "ingest: BGRA -> RGBA swizzle + rotate 90 + clone (as in the FFI today)",
        30,
        || {
            let mut rgba = Vec::with_capacity(bgra.len());
            for px in bgra.as_chunks::<4>().0 {
                rgba.extend_from_slice(&[px[2], px[1], px[0], 255]);
            }
            let (_, _, out) = rotate_clockwise(&rgba, 1280, 720, 90);
            std::hint::black_box(out.clone());
        },
    );
}

/// What the app's one `StudioHost.lock` (an `NSLock` held across every engine call: each camera's picture, each block of
/// microphone sound, each picture read, every request) does to the main thread's requests while three cameras and a
/// microphone are feeding the engine. `HEAT_LOCK=wide` is the app as built (every call under the one lock), `narrow` takes the
/// feeds and the picture reads out from under it (the engine has its own locks), leaving it for requests only.
/// "main" is a thread that asks for the state every 100 ms the way a tap or the model's refresh does, and prints how long
/// it waited for the lock and how long the engine took.
#[test]
#[ignore = "a measurement, run by hand"]
fn host_lock_contention_main_waits() {
    use std::sync::{Arc, Mutex};
    let (w, hh, stride) = (1280usize, 720usize, 1280usize * 4 + 64);
    let secs: f64 = std::env::var("HEAT_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(10.0);
    let cams: usize = std::env::var("HEAT_CAMS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(3);
    let wide = std::env::var("HEAT_LOCK")
        .map(|v| v != "narrow")
        .unwrap_or(true);
    let rotation: u32 = std::env::var("HEAT_ROT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(90);
    let h = snapeye_studio_new(std::ptr::null(), std::ptr::null());
    let all = ["hx1", "hx2", "hx3"];
    let ids = &all[..cams];
    for id in ids {
        let r = call(
            h,
            &format!(
                r#"{{"op":"press","id":"source_add","arg":{{"id":"{id}","name":"{id}","kind":"external"}}}}"#
            ),
        );
        assert_eq!(r["ok"], true, "{r}");
    }
    let mut bgra = vec![0u8; stride * hh];
    for (i, b) in bgra.iter_mut().enumerate() {
        *b = (i * 31 % 251) as u8;
    }
    let cids: Vec<CString> = ids.iter().map(|s| CString::new(*s).unwrap()).collect();
    let mut up = false;
    for _ in 0..60 {
        // SAFETY: live host, NUL-terminated id, stride * hh readable bytes.
        if unsafe {
            snapeye_studio_source_frame_bgra_rotated(
                h,
                cids[0].as_ptr(),
                w as u32,
                hh as u32,
                stride,
                bgra.as_ptr(),
                1,
                rotation,
            )
        } == 1
        {
            up = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    if !up {
        eprintln!("no engine here");
        unsafe { snapeye_studio_free(h) };
        return;
    }
    let _ = call(h, r#"{"op":"press","id":"preview:hx1","arg":null}"#);
    let swift_lock = Arc::new(Mutex::new(()));
    let hostp = h as usize;
    let start = Instant::now();
    let stats = |mut v: Vec<f64>| -> String {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let n = v.len().max(1);
        format!(
            "n={} mean {:.2} p50 {:.2} p99 {:.2} max {:.2} ms",
            v.len(),
            v.iter().sum::<f64>() / n as f64,
            v.get(n / 2).copied().unwrap_or(0.0),
            v.get((n * 99 / 100).min(n - 1)).copied().unwrap_or(0.0),
            v.last().copied().unwrap_or(0.0)
        )
    };
    let mut threads = vec![];
    for cid in cids.iter() {
        let cid = cid.clone();
        let (bgra, lk) = (bgra.clone(), swift_lock.clone());
        threads.push(std::thread::spawn(move || {
            let h = hostp as *mut StudioHost;
            let (mut lat, mut held) = (vec![], vec![]);
            let mut next = Instant::now();
            while start.elapsed().as_secs_f64() < secs {
                let copy = bgra.clone(); // Data(bytes:count:)
                let t = Instant::now();
                let g = wide.then(|| lk.lock().unwrap());
                let t2 = Instant::now();
                unsafe {
                    snapeye_studio_source_frame_bgra_rotated(
                        h,
                        cid.as_ptr(),
                        w as u32,
                        hh as u32,
                        stride,
                        copy.as_ptr(),
                        1,
                        rotation,
                    )
                };
                held.push(t2.elapsed().as_secs_f64() * 1000.0);
                drop(g);
                lat.push(t.elapsed().as_secs_f64() * 1000.0);
                next += std::time::Duration::from_micros(33_333);
                if let Some(s) = next.checked_duration_since(Instant::now()) {
                    std::thread::sleep(s);
                }
            }
            (lat, held)
        }));
    }
    let mic = {
        let lk = swift_lock.clone();
        std::thread::spawn(move || {
            let h = hostp as *mut StudioHost;
            let id = CString::new("mic1").unwrap();
            let block = vec![0.1f32; 1024];
            let mut lat = vec![];
            let mut next = Instant::now();
            while start.elapsed().as_secs_f64() < secs {
                let t = Instant::now();
                let g = wide.then(|| lk.lock().unwrap());
                unsafe { snapeye_studio_feed_audio(h, id.as_ptr(), block.as_ptr(), block.len()) };
                drop(g);
                lat.push(t.elapsed().as_secs_f64() * 1000.0);
                next += std::time::Duration::from_micros(21_333);
                if let Some(s) = next.checked_duration_since(Instant::now()) {
                    std::thread::sleep(s);
                }
            }
            lat
        })
    };
    // the picture pump: program and preview at 10 Hz
    let pump = {
        let lk = swift_lock.clone();
        std::thread::spawn(move || {
            let h = hostp as *mut StudioHost;
            let mut buf = vec![0u8; 1920 * 1080 * 4];
            let mut next = Instant::now();
            while start.elapsed().as_secs_f64() < secs {
                for preview in [0, 1] {
                    let g = wide.then(|| lk.lock().unwrap());
                    let (mut ww, mut h2) = (0u32, 0u32);
                    unsafe {
                        snapeye_studio_frame(
                            h,
                            preview,
                            &mut ww,
                            &mut h2,
                            buf.as_mut_ptr(),
                            buf.len(),
                        )
                    };
                    std::hint::black_box(
                        buf[..(ww as usize * h2 as usize * 4).min(buf.len())].to_vec(),
                    );
                    drop(g);
                }
                next += std::time::Duration::from_millis(100);
                if let Some(s) = next.checked_duration_since(Instant::now()) {
                    std::thread::sleep(s);
                }
            }
        })
    };
    // "main": a request every 100 ms, always under the lock (the model's refresh, a tap, the entitlement, the strip's watch)
    let (mut waits, mut took) = (vec![], vec![]);
    let mut next = Instant::now();
    while start.elapsed().as_secs_f64() < secs {
        let t = Instant::now();
        let g = swift_lock.lock().unwrap();
        waits.push(t.elapsed().as_secs_f64() * 1000.0);
        let t2 = Instant::now();
        let _ = call(h, r#"{"op":"state"}"#);
        took.push(t2.elapsed().as_secs_f64() * 1000.0);
        drop(g);
        next += std::time::Duration::from_millis(100);
        if let Some(s) = next.checked_duration_since(Instant::now()) {
            std::thread::sleep(s);
        }
    }
    println!(
        "lock={} cameras={cams}",
        if wide { "wide" } else { "narrow" }
    );
    println!("main  wait for the lock : {}", stats(waits));
    println!("main  engine took (state): {}", stats(took));
    for (n, t) in threads.into_iter().enumerate() {
        let (lat, held) = t.join().unwrap();
        println!("cam {n} call incl. wait   : {}", stats(lat));
        println!("cam {n} held the lock for : {}", stats(held));
    }
    println!("mic   call incl. wait   : {}", stats(mic.join().unwrap()));
    pump.join().unwrap();
    unsafe { snapeye_studio_free(h) };
}
