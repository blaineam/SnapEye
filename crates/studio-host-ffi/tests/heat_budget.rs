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
