//! Recording and re-reading through an app's registered writer and reader (what Swift's
//! AVAssetWriter and AVAssetReader plug into on iOS and macOS), exercised with Rust stand-ins.
#![cfg(not(windows))]

use std::collections::HashMap;
use std::ffi::{c_char, c_void, CStr};
use std::sync::Mutex;

use studio_core::edit::Origin;
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::{secs, Fps};
use studio_video::callbacks::{
    set_reader_callbacks, set_sink_callbacks, ReaderCallbacks, SinkCallbacks,
};
use studio_video::engine::Engine;
use studio_video::program::Program;
use studio_video::sources::ColorSource;
use studio_video::{default_sinks, gpu_for_tests, open_iso};

/// path -> (width, height, pictures as (pts, bgra))
type Files = HashMap<String, (u32, u32, Vec<(u64, Vec<u8>)>)>;
static FILES: Mutex<Option<Files>> = Mutex::new(None);

struct Cursor {
    path: String,
    at: usize,
}

fn cstr(p: *const c_char) -> String {
    // SAFETY: the caller passes a NUL-terminated path.
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
}

extern "C" fn create(
    _u: *mut c_void,
    path: *const c_char,
    w: u32,
    h: u32,
    _n: u32,
    _d: u32,
) -> *mut c_void {
    let p = cstr(path);
    if p.contains("refuse") {
        return std::ptr::null_mut();
    }
    FILES
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(p.clone(), (w, h, Vec::new()));
    Box::into_raw(Box::new(p)).cast()
}

extern "C" fn write(
    _u: *mut c_void,
    handle: *mut c_void,
    bgra: *const u8,
    w: u32,
    h: u32,
    stride: u32,
    pts: u64,
) -> i32 {
    // SAFETY: `handle` came from `create` above and `bgra` holds stride * h bytes.
    let path = unsafe { &*(handle as *const String) };
    let data = unsafe { std::slice::from_raw_parts(bgra, (stride * h) as usize) }.to_vec();
    let mut g = FILES.lock().unwrap();
    let f = g.as_mut().unwrap().get_mut(path).unwrap();
    if (w, h) != (f.0, f.1) {
        return -2;
    }
    f.2.push((pts, data));
    0
}

extern "C" fn finish(_u: *mut c_void, handle: *mut c_void) -> i64 {
    // SAFETY: the handle is ours and is released here.
    let path = unsafe { Box::from_raw(handle as *mut String) };
    FILES.lock().unwrap().as_ref().unwrap()[&*path].2.len() as i64
}

/// path -> (rate, channels, first position, samples)
type AudioFiles = HashMap<String, (u32, u32, u64, Vec<f32>)>;
static AUDIO: Mutex<Option<AudioFiles>> = Mutex::new(None);

extern "C" fn write_audio(
    _u: *mut c_void,
    handle: *mut c_void,
    samples: *const f32,
    frames: u32,
    channels: u32,
    rate: u32,
    at_us: u64,
) -> i32 {
    // SAFETY: handle from `create`; `samples` holds frames * channels floats.
    let path = unsafe { &*(handle as *const String) }.clone();
    let data = unsafe { std::slice::from_raw_parts(samples, (frames * channels) as usize) };
    let mut g = AUDIO.lock().unwrap();
    let e = g.get_or_insert_with(HashMap::new).entry(path).or_insert((
        rate,
        channels,
        at_us,
        Vec::new(),
    ));
    e.3.extend_from_slice(data);
    0
}

extern "C" fn r_open(
    _u: *mut c_void,
    path: *const c_char,
    w: *mut u32,
    h: *mut u32,
) -> *mut c_void {
    let p = cstr(path);
    let g = FILES.lock().unwrap();
    let Some(f) = g.as_ref().and_then(|m| m.get(&p)) else {
        return std::ptr::null_mut();
    };
    // SAFETY: the engine passes valid out-pointers.
    unsafe {
        *w = f.0;
        *h = f.1;
    }
    Box::into_raw(Box::new(Cursor { path: p, at: 0 })).cast()
}

extern "C" fn r_next(
    _u: *mut c_void,
    handle: *mut c_void,
    rgba: *mut u8,
    cap: usize,
    pts: *mut u64,
) -> i32 {
    // SAFETY: `handle` is a Cursor from `r_open`; `rgba` has `cap` bytes.
    let c = unsafe { &mut *(handle as *mut Cursor) };
    let g = FILES.lock().unwrap();
    let f = &g.as_ref().unwrap()[&c.path];
    let Some((t, bgra)) = f.2.get(c.at) else {
        return 0;
    };
    assert_eq!(bgra.len(), cap);
    let out = unsafe { std::slice::from_raw_parts_mut(rgba, cap) };
    for (o, p) in out.chunks_mut(4).zip(bgra.chunks(4)) {
        o.copy_from_slice(&[p[2], p[1], p[0], 255]);
    }
    unsafe { *pts = *t };
    c.at += 1;
    1
}

/// The sound the fake file holds: 1.25 s of a ramp, so the pulled chunks can be checked exactly.
const FAKE_SOUND_FRAMES: u64 = 60_000;

extern "C" fn r_audio(
    _u: *mut c_void,
    handle: *mut c_void,
    at_us: u64,
    frames: u32,
    out: *mut f32,
) -> i32 {
    // SAFETY: `handle` from `r_open`; `out` has frames * 2 floats.
    let c = unsafe { &*(handle as *const Cursor) };
    if c.path.contains("silent") {
        return 0;
    }
    let first = at_us * 48_000 / 1_000_000;
    let o = unsafe { std::slice::from_raw_parts_mut(out, frames as usize * 2) };
    let mut real = 0;
    for (i, f) in o.chunks_mut(2).enumerate() {
        let n = first + i as u64;
        if n < FAKE_SOUND_FRAMES {
            f[0] = n as f32 / FAKE_SOUND_FRAMES as f32;
            f[1] = -f[0];
            real += 1;
        } else {
            f.fill(0.0);
        }
    }
    real
}

extern "C" fn r_rewind(_u: *mut c_void, handle: *mut c_void) -> i32 {
    // SAFETY: as above.
    unsafe { &mut *(handle as *mut Cursor) }.at = 0;
    0
}

extern "C" fn r_close(_u: *mut c_void, handle: *mut c_void) {
    // SAFETY: the handle is released here.
    drop(unsafe { Box::from_raw(handle as *mut Cursor) });
}

#[test]
fn a_registered_writer_and_reader_record_and_replay_a_session() {
    let Some(gpu) = gpu_for_tests() else { return };
    assert!(
        default_sinks(false).is_some() || std::env::var("STUDIO_REQUIRE_GST").is_err(),
        "baseline"
    );
    set_sink_callbacks(Some(SinkCallbacks {
        user: std::ptr::null_mut(),
        create,
        write,
        finish,
        write_audio: Some(write_audio),
    }));
    set_reader_callbacks(Some(ReaderCallbacks {
        user: std::ptr::null_mut(),
        open: r_open,
        next: r_next,
        rewind: r_rewind,
        close: r_close,
        read_audio: Some(r_audio),
    }));
    let sinks = default_sinks(false).expect("the app's writer is used");

    let mut p = Project::new("t");
    p.canvas.width = 64;
    p.canvas.height = 36;
    p.fps = Fps::F25;
    p.sources.push(Source {
        id: "cam".into(),
        name: "cam".into(),
        kind: SourceKind::Camera {
            device: "cam".into(),
        },
    });
    p.scenes.push(Scene {
        id: "s".into(),
        name: "s".into(),
        layers: vec![Layer::full("cam")],
    });
    let mut eng = Engine::new(Studio::new(p), Program::new(gpu, 64, 36));
    eng.add_source(
        "cam",
        Box::new(ColorSource::new(64, 36, [200, 40, 20, 255])),
    );
    eng.studio.switch(0, "s", None, Origin::Manual).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_path_buf();
    eng.start_recording(0, &dir, sinks).unwrap();
    let mut audio = eng.audio_sinks().expect("recording");
    for i in 0..5u64 {
        audio
            .program
            .write(&studio_core::audio_track::AudioBlock {
                at_us: i * 10_000,
                rate: 48_000,
                channels: 2,
                samples: vec![0.1; 480 * 2],
            })
            .unwrap();
    }
    for n in 0..10u64 {
        eng.tick(Fps::F25.time_of(n)).unwrap();
    }
    let m = eng.stop_recording(secs(1)).unwrap();
    assert!(m.problems.is_empty(), "{:?}", m.problems);
    assert_eq!(m.sources.len(), 1);

    // What the writer got: BGRA, in time order, both files.
    let iso_path = dir.join(&m.sources[0].file).display().to_string();
    {
        let g = FILES.lock().unwrap();
        let files = g.as_ref().unwrap();
        let (w, h, pics) = &files[&iso_path];
        assert_eq!((*w, *h), (64, 36));
        assert_eq!(
            pics.len(),
            2,
            "a still source: its picture, held to the stop time"
        );
        assert!(
            pics.windows(2).all(|w| w[0].0 <= w[1].0),
            "times go forward"
        );
        assert_eq!(
            pics[0].1[..4],
            [20, 40, 200, 255],
            "BGRA order for a red-ish picture"
        );
        let program = &files[&dir.join("program.mp4").display().to_string()];
        assert_eq!(
            program.2.len(),
            11,
            "a picture every tick, and the last held to the stop time"
        );
    }

    // Audio went through the same writer, into the program file, in order.
    {
        let g = AUDIO.lock().unwrap();
        let (rate, ch, _, samples) =
            &g.as_ref().unwrap()[&dir.join("program.mp4").display().to_string()];
        assert_eq!((*rate, *ch), (48_000, 2));
        // 50 ms of signal, then silence up to the 1 s the recording ran.
        assert_eq!(samples.len(), 48_000 * 2);
        assert!(samples[..5 * 480 * 2].iter().all(|v| *v == 0.1));
        assert!(samples[5 * 480 * 2..].iter().all(|v| *v == 0.0));
        assert!(g.as_ref().unwrap().len() == 1, "only the program had audio");
    }

    // The reader gives RGBA back through `open_iso`, and rewinds.
    let mut r = open_iso(std::path::Path::new(&iso_path), 64, 36, Fps::F25).expect("opens");
    let f = r.frame_at(Fps::F25.time_of(5)).expect("a picture");
    assert_eq!((f.width, f.height), (64, 36));
    assert_eq!(f.pixel(10, 10), [200, 40, 20, 255]);
    assert!(f.pts <= Fps::F25.time_of(5));
    assert!(r.frame_at(0).is_some(), "rewinds to the start");
    assert!(open_iso(std::path::Path::new("/virtual/none.mp4"), 1, 1, Fps::F25).is_err());

    // The recorded sound, pulled through the app's reader in 1 s chunks: all of it, nothing more.
    let pcm = studio_video::rerender_audio::platform_audio()(std::path::Path::new(&iso_path))
        .expect("the app's reader has sound for this file");
    assert_eq!((pcm.rate, pcm.channels), (48_000, 2));
    assert_eq!(pcm.samples.len(), 2 * 60_000, "exactly the real frames");
    assert_eq!(pcm.samples[2 * 30_000], 0.5);
    assert_eq!(pcm.samples[2 * 30_000 + 1], -0.5);
    assert!(
        studio_video::rerender_audio::platform_audio()(std::path::Path::new(
            &dir.join("silent.mp4")
        ))
        .is_none(),
        "a missing or soundless file has no audio"
    );

    // A writer that refuses is an error, not a crash.
    let mut s2 = default_sinks(false).unwrap();
    assert!(s2
        .create(std::path::Path::new("/virtual/refuse.mp4"), 8, 8, Fps::F25)
        .is_err());
    set_sink_callbacks(None);
    set_reader_callbacks(None);
}
