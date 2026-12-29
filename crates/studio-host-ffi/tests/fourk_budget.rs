//! What a 4K (3840 by 2160) recording costs the engine, at what the phone does while it records: cameras pushed from their own
//! threads with capture times, a microphone (so pictures are held to meet the sound), a 2868-wide picture on the screen read ten
//! times a second, the program and every source written through a writer that copies each picture as `AVAssetWriter`'s pixel
//! buffers do. Printed, never asserted (a time budget on a shared machine is an unreliable test):
//! `cargo test -p studio-host-ffi --release --test fourk_budget -- --ignored --nocapture`
//! `FOURK_OUT` program lines (2160), `FOURK_CAM` camera lines (2160), `FOURK_CAMS` cameras (1), `FOURK_VIEW` screen width (2868),
//! `FOURK_LIGHT=1` no file per source, `FOURK_SECS` (10), `FOURK_ENC_MS` time the writer pretends the encoder makes it wait (0).
#![allow(unsafe_code)]

use std::ffi::{c_char, c_void, CString};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use studio_host_ffi::*;

fn env(name: &str, or: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(or)
}

struct File {
    name: String,
    pool: Mutex<Vec<u8>>,
    pictures: AtomicU64,
    write_us: AtomicU64,
}

static ENC_MS: AtomicU64 = AtomicU64::new(0);

extern "C" fn create(
    _: *mut c_void,
    path: *const c_char,
    w: u32,
    h: u32,
    _: u32,
    _: u32,
) -> *mut c_void {
    // SAFETY: the engine gives a NUL-terminated path.
    let path = unsafe { std::ffi::CStr::from_ptr(path) }.to_string_lossy();
    Box::into_raw(Box::new(File {
        name: path.rsplit('/').next().unwrap_or("").into(),
        pool: Mutex::new(vec![0; w as usize * h as usize * 4]),
        pictures: AtomicU64::new(0),
        write_us: AtomicU64::new(0),
    }))
    .cast()
}
extern "C" fn write(
    _: *mut c_void,
    handle: *mut c_void,
    bgra: *const u8,
    _w: u32,
    h: u32,
    stride: u32,
    _pts: u64,
) -> i32 {
    // SAFETY: `create` made the handle; the picture is `stride * h` bytes.
    let (f, px) = unsafe {
        (
            &*handle.cast::<File>(),
            std::slice::from_raw_parts(bgra, stride as usize * h as usize),
        )
    };
    let t = Instant::now();
    f.pool.lock().unwrap()[..px.len()].copy_from_slice(px);
    std::thread::sleep(Duration::from_millis(ENC_MS.load(Relaxed)));
    f.write_us
        .fetch_add(t.elapsed().as_micros() as u64, Relaxed);
    f.pictures.fetch_add(1, Relaxed);
    0
}
extern "C" fn finish(_: *mut c_void, handle: *mut c_void) -> i64 {
    // SAFETY: `create` made the handle and this is its last use.
    let f = unsafe { Box::from_raw(handle.cast::<File>()) };
    let n = f.pictures.load(Relaxed);
    println!(
        "file {}: {n} pictures, {:.2} ms in the writer each",
        f.name,
        f.write_us.load(Relaxed) as f64 / 1000.0 / n.max(1) as f64
    );
    n as i64
}
extern "C" fn write_audio(
    _: *mut c_void,
    _: *mut c_void,
    _: *const f32,
    _: u32,
    _: u32,
    _: u32,
    _: u64,
) -> i32 {
    0
}

fn call(h: *mut StudioHost, req: &str) -> serde_json::Value {
    let c = CString::new(req).unwrap();
    // SAFETY: h is live and c is NUL-terminated; the reply is freed once.
    unsafe {
        let p = snapeye_studio_dispatch(h, c.as_ptr());
        assert!(!p.is_null());
        let v = serde_json::from_str(std::ffi::CStr::from_ptr(p).to_str().unwrap()).unwrap();
        snapeye_studio_string_free(p);
        v
    }
}

#[test]
#[ignore = "a measurement, run by hand"]
fn four_k_recording_cost() {
    let (out, cam) = (env("FOURK_OUT", 2160), env("FOURK_CAM", 2160));
    let (cams, view, secs) = (
        env("FOURK_CAMS", 1) as usize,
        env("FOURK_VIEW", 2868) as u32,
        env("FOURK_SECS", 10),
    );
    ENC_MS.store(env("FOURK_ENC_MS", 0), Relaxed);
    let (w, hh) = ((cam * 16 / 9) as usize, cam as usize);
    let stride = w * 4;
    snapeye_studio_set_output_size((out * 16 / 9) as u32, out as u32);
    snapeye_studio_set_view_size(view, view * 9 / 16);
    snapeye_studio_set_light_recording(i32::from(std::env::var("FOURK_LIGHT").is_ok()));
    snapeye_studio_set_sink_callbacks(
        std::ptr::null_mut(),
        Some(create),
        Some(write),
        Some(finish),
        Some(write_audio),
    );
    let dir = std::env::temp_dir().join(format!("snapeye-fourk-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let cdir = CString::new(dir.to_str().unwrap()).unwrap();
    let h = snapeye_studio_new(cdir.as_ptr(), std::ptr::null());
    let ids: Vec<String> = (1..=cams).map(|i| format!("cam{i}x")).collect();
    for id in &ids {
        let r = call(
            h,
            &format!(
                r#"{{"op":"press","id":"source_add","arg":{{"id":"{id}","name":"{id}","kind":"external","scene":true}}}}"#
            ),
        );
        assert_eq!(r["ok"], true, "{r}");
    }
    let hostp = h as usize;
    let running = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let mut threads = vec![];
    for id in &ids {
        let (cid, run) = (CString::new(id.as_str()).unwrap(), running.clone());
        threads.push(std::thread::spawn(move || {
            let h = hostp as *mut StudioHost;
            let mut bgra: Vec<u8> = (0..stride * hh).map(|i| (i * 31 % 251) as u8).collect();
            let (mut total, mut n, mut worst, mut late) = (0f64, 0u32, 0f64, 0u32);
            let mut next = Instant::now();
            while run.load(Relaxed) {
                bgra[n as usize % 4096] ^= 0x55; // a picture is never the one before
                let t = Instant::now();
                // SAFETY: live host, NUL-terminated id, stride * hh readable bytes.
                unsafe {
                    snapeye_studio_source_frame_bgra_rotated_at(
                        h,
                        cid.as_ptr(),
                        w as u32,
                        hh as u32,
                        stride,
                        bgra.as_ptr(),
                        1,
                        0,
                        40_000,
                    )
                };
                let d = t.elapsed().as_secs_f64() * 1000.0;
                (total, n, worst) = (total + d, n + 1, worst.max(d));
                next += Duration::from_micros(33_333);
                match next.checked_duration_since(Instant::now()) {
                    Some(s) => std::thread::sleep(s),
                    None => {
                        // the capture queue throws late pictures away
                        late += 1;
                        next = Instant::now();
                    }
                }
            }
            println!(
                "camera: {n} pictures, mean {:.2} ms in the engine call, worst {worst:.1} ms, {late} late",
                total / f64::from(n.max(1))
            );
        }));
    }
    let run = running.clone();
    threads.push(std::thread::spawn(move || {
        let h = hostp as *mut StudioHost;
        let id = CString::new("mic1").unwrap();
        let block = vec![0.1f32; 4800];
        let mut next = Instant::now();
        while run.load(Relaxed) {
            // SAFETY: as above. A tenth of a second a buffer, as the phone's microphone gives it.
            unsafe { snapeye_studio_feed_audio_at(h, id.as_ptr(), block.as_ptr(), 4800, 110_000) };
            next += Duration::from_millis(100);
            if let Some(s) = next.checked_duration_since(Instant::now()) {
                std::thread::sleep(s);
            }
        }
    }));
    let run = running.clone();
    threads.push(std::thread::spawn(move || {
        let h = hostp as *mut StudioHost;
        let mut buf = vec![0u8; 3840 * 2160 * 4];
        while run.load(Relaxed) {
            for preview in [0, 1] {
                let (mut ww, mut h2) = (0u32, 0u32);
                // SAFETY: live host, a buffer of the length given.
                unsafe {
                    snapeye_studio_frame(h, preview, &mut ww, &mut h2, buf.as_mut_ptr(), buf.len())
                };
                std::hint::black_box(buf[..ww as usize * h2 as usize * 4].to_vec());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }));
    std::thread::sleep(Duration::from_secs(1));
    for (press, arg) in [
        (format!("preview:{}", ids[0]), "null"),
        ("cut".into(), "null"),
        (format!("preview:{}", ids[cams - 1]), "null"),
        (
            "thumbnails_watch".into(),
            r#"{"client":"ios-strip","scenes":["cam1x"],"max_w":320,"fps":3}"#,
        ),
    ] {
        let r = call(
            h,
            &format!(r#"{{"op":"press","id":"{press}","arg":{arg}}}"#),
        );
        if r["ok"] != true {
            println!("{press}: {r}");
        }
    }
    std::thread::sleep(Duration::from_secs(1));
    let r = call(h, r#"{"op":"press","id":"record"}"#);
    assert_eq!(r["ok"], true, "{r}");
    println!("--- recording {secs} s: program {out} lines, {cams} camera(s) of {cam} lines, screen {view} wide");
    std::thread::sleep(Duration::from_secs(secs));
    let t = Instant::now();
    let r = call(h, r#"{"op":"press","id":"record"}"#);
    assert_eq!(r["ok"], true, "{r}");
    println!("--- stop took {:.0} ms", t.elapsed().as_secs_f64() * 1000.0);
    std::thread::sleep(Duration::from_secs(2));
    running.store(false, Relaxed);
    for t in threads {
        t.join().unwrap();
    }
    // SAFETY: made above, freed once, nothing uses it any more.
    unsafe { snapeye_studio_free(h) };
    for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        if let Ok(m) = std::fs::read_to_string(e.path().join("iso.json")) {
            let v: serde_json::Value = serde_json::from_str(&m).unwrap_or_default();
            println!("manifest: problems {}", v["problems"]);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The CPU steps a 4K picture meets, one at a time.
#[test]
#[ignore = "a measurement, run by hand"]
fn four_k_picture_steps() {
    use studio_video::frame::Frame;
    fn time(label: &str, mut f: impl FnMut()) {
        f();
        let t = Instant::now();
        for _ in 0..20 {
            f();
        }
        println!("{label}: {:.2} ms", t.elapsed().as_secs_f64() * 50.0);
    }
    let px: Vec<u8> = (0..3840usize * 2160 * 4)
        .map(|i| (i * 31 % 251) as u8)
        .collect();
    let f = Frame::new(3840, 2160, px.clone(), 0);
    let mut dst = px.clone();
    time("scale 3840x2160 to 2868x1612 on the CPU", || {
        std::hint::black_box(f.scaled(2868, 1612));
    });
    time("RGBA to BGRA in a new buffer (to_bgra)", || {
        std::hint::black_box(f.to_bgra());
    });
    time("copy 33 MB into a new buffer", || {
        std::hint::black_box(px.to_vec());
    });
    time("copy 33 MB into a buffer already there", || {
        dst.copy_from_slice(&px);
        std::hint::black_box(&dst);
    });
    time("camera BGRA to upright RGBA, not turned", || {
        std::hint::black_box(bgra_to_upright_rgba(&px, 3840 * 4, 3840, 2160, true, 0));
    });
    time("camera BGRA to upright RGBA, turned 90", || {
        std::hint::black_box(bgra_to_upright_rgba(&px, 3840 * 4, 3840, 2160, true, 90));
    });
    time("thumb_of 3840x2160 to 160x90", || {
        std::hint::black_box(studio_video::engine::thumb_of(&f, 160, 90));
    });
}
