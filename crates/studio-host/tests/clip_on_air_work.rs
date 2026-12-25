//! What a portrait video on air costs the render tick, counted, not timed: how many bytes of
//! picture the tick thread resizes, copies or allocates in a tick that shows the video, against a
//! tick that shows a camera, and how often the tick goes to the clip sound decoder's lock.
//!
//! The owner's recording (build .309.8, 1080p30, iPhone) dropped to 6-11 pictures a second exactly
//! while a portrait video was on air. The host used to open every clip with a fit size, so each
//! decoded picture was resized and copied onto a canvas-sized picture inside the tick, under the
//! engine lock. This drives the host's own path (`ClipHost::sync` opens the file through the
//! app's reader functions, the same functions the phone registers) with a generated portrait file
//! and counts what the tick thread makes (`studio_video::frame::work`, kept per thread, so the
//! decoder's own work on its own thread is not counted against the tick).
//!
//! Nothing here sleeps or times anything: the decoder is waited for by its own signal, the clock is
//! a virtual one, and the checks are on byte counts and picture counts.
//!
//! Needs a graphics adapter (the engine draws): without one it fails, loudly, unless
//! `STUDIO_ALLOW_NO_GPU=1` is set on purpose.

#![cfg(not(windows))]

use std::ffi::{c_char, c_void};
use std::sync::Mutex;

use studio_audio::mixer::{Bus, Channel};
use studio_audio_rt::engine::Engine as AudioEngine;
use studio_core::edit::Origin;
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::Fps;
use studio_host::clips::ClipHost;
use studio_video::callbacks::{
    set_clip_reader_callbacks, set_reader_callbacks, ClipInfoC, ClipReaderCallbacks,
    ReaderCallbacks,
};
use studio_video::engine::Engine;
use studio_video::frame::work;
use studio_video::program::Program;
use studio_video::record::{MemoryFactory, MemoryStore};
use studio_video::{gpu_required_for_tests, Frame};

/// The portrait video: 360 x 640, 30 pictures a second, 6 s, with a tone for sound.
const W: u32 = 360;
const H: u32 = 640;
const FRAMES: u64 = 180;
const CANVAS: (u32, u32) = (640, 360);
const STEP: u64 = 33_333;

struct Reader {
    next: u64,
}

extern "C" fn r_open(_u: *mut c_void, _p: *const c_char, w: *mut u32, h: *mut u32) -> *mut c_void {
    // SAFETY: the engine passes valid out-pointers.
    unsafe {
        *w = W;
        *h = H;
    }
    Box::into_raw(Box::new(Reader { next: 0 })).cast()
}

extern "C" fn r_next(
    _u: *mut c_void,
    h: *mut c_void,
    rgba: *mut u8,
    cap: usize,
    pts: *mut u64,
) -> i32 {
    // SAFETY: `h` came from `r_open`; the buffer holds `cap` bytes.
    unsafe {
        let r = &mut *h.cast::<Reader>();
        if r.next >= FRAMES {
            return 0;
        }
        let buf = std::slice::from_raw_parts_mut(rgba, cap);
        buf.fill(40);
        buf[0] = r.next as u8;
        buf[3] = 255;
        *pts = r.next * STEP;
        r.next += 1;
    }
    1
}

extern "C" fn r_rewind(_u: *mut c_void, h: *mut c_void) -> i32 {
    // SAFETY: as above.
    unsafe { (*h.cast::<Reader>()).next = 0 };
    0
}

extern "C" fn r_close(_u: *mut c_void, h: *mut c_void) {
    // SAFETY: `h` came from `r_open` and is closed once.
    drop(unsafe { Box::from_raw(h.cast::<Reader>()) });
}

extern "C" fn r_audio(
    _u: *mut c_void,
    _h: *mut c_void,
    at_us: u64,
    frames: u32,
    out: *mut f32,
) -> i32 {
    let start = at_us * 48_000 / 1_000_000;
    let total = FRAMES * 1_600;
    let mut real = 0;
    // SAFETY: `out` holds `frames` stereo float frames.
    unsafe {
        let o = std::slice::from_raw_parts_mut(out, frames as usize * 2);
        for i in 0..frames as u64 {
            let f = start + i;
            let v = if f < total {
                0.4 * (f as f32 * 2.0 * std::f32::consts::PI * 440.0 / 48_000.0).sin()
            } else {
                0.0
            };
            o[i as usize * 2] = v;
            o[i as usize * 2 + 1] = v;
            if f < total {
                real += 1;
            }
        }
    }
    real
}

extern "C" fn c_seek(_u: *mut c_void, h: *mut c_void, at_us: u64) -> i32 {
    // SAFETY: as above.
    unsafe { (*h.cast::<Reader>()).next = (at_us / STEP).min(FRAMES) };
    0
}

extern "C" fn c_info(_u: *mut c_void, _h: *mut c_void, out: *mut ClipInfoC) -> i32 {
    // SAFETY: valid out-pointer.
    unsafe {
        *out = ClipInfoC {
            duration_us: FRAMES * STEP,
            width: W,
            height: H,
            fps_num: 30,
            fps_den: 1,
            has_audio: 1,
            rotation: 0,
        };
    }
    0
}

/// The app's reader functions are process-wide: one test at a time in this file.
static ONE: Mutex<()> = Mutex::new(());

fn project() -> Project {
    let mut p = Project::new("t");
    p.canvas.width = CANVAS.0;
    p.canvas.height = CANVAS.1;
    p.fps = Fps::F30;
    p.sources.push(Source {
        id: "cam".into(),
        name: "Camera".into(),
        kind: SourceKind::Camera {
            device: "front".into(),
        },
    });
    p.scenes.push(Scene {
        id: "cam".into(),
        name: "cam".into(),
        layers: vec![Layer::full("cam")],
    });
    p
}

fn camera_picture(now: u64) -> Frame {
    // What the phone hands over: a new allocation of a canvas-sized picture, made off the tick.
    Frame::new(
        CANVAS.0,
        CANVAS.1,
        vec![(now % 200) as u8; (CANVAS.0 * CANVAS.1 * 4) as usize],
        now,
    )
}

/// What one tick cost the tick thread, and whether it carried the video's picture.
struct Tick {
    work: work::Work,
}

#[test]
fn a_portrait_video_on_air_costs_the_tick_no_resize_and_no_more_copying_than_a_camera() {
    let Some(gpu) = gpu_required_for_tests() else {
        return;
    };
    let _alone = ONE.lock().unwrap_or_else(|e| e.into_inner());
    set_reader_callbacks(Some(ReaderCallbacks {
        user: std::ptr::null_mut(),
        open: r_open,
        next: r_next,
        rewind: r_rewind,
        close: r_close,
        read_audio: Some(r_audio),
    }));
    set_clip_reader_callbacks(Some(ClipReaderCallbacks {
        user: std::ptr::null_mut(),
        seek: c_seek,
        info: c_info,
    }));

    let mut eng = Engine::new(
        Studio::new(project()),
        Program::new(gpu, CANVAS.0, CANVAS.1),
    );
    // The file goes into the media pool and becomes a clip with its own scene, as the page does.
    for (id, arg) in [
        (
            "media_import",
            serde_json::json!({"id":"intro","path":"/portrait.mov","name":"Portrait","duration_us":FRAMES * STEP,
                "clip":false,"size_bytes":1,"has_audio":true,"width":W,"height":H}),
        ),
        (
            "media_clip_add",
            serde_json::json!({"id":"clip","media":"intro","name":"Portrait"}),
        ),
    ] {
        let r = studio_core::ui::dispatch(
            &mut eng.studio,
            0,
            &serde_json::json!({"op":"press","id":id,"arg":arg}),
        );
        assert_eq!(r["ok"], true, "{id}: {r}");
    }
    let cam = eng.add_push_source("cam", "Camera");
    let audio = Mutex::new(AudioEngine::new(
        48_000,
        vec![Channel::new("mic1", "Host", "program")],
        vec![Bus::new("program", "Program")],
        "program",
    ));
    let mut host = ClipHost::default();
    let log = |m: &str| eprintln!("{m}");
    let mut now = 0u64;

    // Open the clip (the host's own path) and let its first pictures and sound arrive.
    host.sync(&mut eng, &audio, now, &log);
    assert!(host.problem("clip").is_none(), "{:?}", host.problem("clip"));
    assert!(
        host.wait_decoded("clip", 0, 60_000),
        "the decoders produced nothing"
    );
    host.sync(&mut eng, &audio, now, &log);

    // The recording runs the whole time, per-source files too.
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    let prepared = eng
        .prepare_recording(dir.path(), Box::new(MemoryFactory(store.clone())), None)
        .unwrap();
    eng.begin_recording(prepared, 0).unwrap();

    // Camera scene: 30 ticks.
    eng.studio.switch(now, "cam", None, Origin::Manual).unwrap();
    let mut camera: Vec<Tick> = Vec::new();
    for _ in 0..30 {
        now += STEP;
        host.sync(&mut eng, &audio, now, &log);
        cam.set_frame(camera_picture(now));
        work::take();
        eng.tick(now).unwrap();
        camera.push(Tick { work: work::take() });
        audio.lock().unwrap().process(&[], 1600);
    }

    // Clip scene: 60 ticks (2 s of the video), the sound rendered a block per tick.
    eng.studio
        .switch(now, "clip", None, Origin::Manual)
        .unwrap();
    let takes_before = host.audio_lock_takes("clip").unwrap_or(0);
    let mut clip: Vec<Tick> = Vec::new();
    for _ in 0..60 {
        now += STEP;
        host.sync(&mut eng, &audio, now, &log);
        // The clip's position this tick, and the decoder's pictures up to it (waited for by the
        // decoder's own signal, so every picture arrives whatever the machine's speed).
        let pos = eng
            .studio
            .clip_view("clip", now)
            .map_or(0, |v| v.position_us);
        assert!(
            host.wait_decoded("clip", pos + STEP, 60_000),
            "the decoder stopped at {pos}"
        );
        cam.set_frame(camera_picture(now));
        work::take();
        eng.tick(now).unwrap();
        let w = work::take();
        audio.lock().unwrap().process(&[], 1600);
        clip.push(Tick { work: w });
    }
    let takes = host.audio_lock_takes("clip").unwrap_or(0) - takes_before;
    eng.stop_recording(now + STEP).unwrap();

    // The video's pictures reached the recording of its own source (so they were delivered to the tick).
    let clip_file = store
        .paths()
        .into_iter()
        .find(|p| p.to_string_lossy().contains("iso-clip"))
        .expect("the clip's own file");
    let pics = store.frames(&clip_file);
    assert!(
        pics.len() >= 40,
        "only {} of the video's pictures reached the recording",
        pics.len()
    );

    let most = |v: &[Tick], f: fn(&work::Work) -> u64| v.iter().map(|t| f(&t.work)).max().unwrap();
    let cam_resampled = most(&camera, |w| w.resampled);
    let cam_copied = most(&camera, |w| w.copied);
    let clip_resampled = most(&clip, |w| w.resampled);
    let clip_copied = most(&clip, |w| w.copied);
    eprintln!(
        "camera ticks: resampled {cam_resampled} B, copied {cam_copied} B (most in a tick); clip ticks: resampled {clip_resampled} B, copied {clip_copied} B; {takes} trips to the sound lock"
    );
    assert_eq!(
        clip_resampled, 0,
        "a tick with the video on air resized {clip_resampled} bytes of picture on the tick thread"
    );
    // Pictures are shared between the holders on the tick (the recorder, the upload, the last-picture
    // slot), not copied: far less than one picture of the video in a whole tick.
    let one_picture = 360 * 640 * 4;
    assert!(
        clip_copied < one_picture / 2 && cam_copied < one_picture / 2,
        "a tick copied {clip_copied} bytes of picture with the video on air, {cam_copied} with the camera (one picture is {one_picture})"
    );
    assert!(
        clip_copied <= cam_copied,
        "a tick with the video on air copied {clip_copied} bytes of picture; a camera tick {cam_copied}"
    );
    // The sound: about one trip to the decoder's lock per block, not one per 64-frame piece.
    assert!(
        takes <= 60 * 2,
        "{takes} trips to the clip sound's lock in 60 blocks (25 a block when read piece by piece)"
    );

    set_clip_reader_callbacks(None);
    set_reader_callbacks(None);
}
