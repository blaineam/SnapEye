//! A portrait video on air must cost the render tick no more than a camera does: its pictures
//! reach the compositor at the file's own size, with no resize or canvas copy on the CPU (the
//! GPU shows a video file whole and centred), and every tick of the recording gets a picture.
//! Nothing here times anything: the checks are on sizes, counts and picture times, on a virtual
//! clock, so they hold on any machine.

use std::time::{Duration, Instant};

use studio_core::edit::Origin;
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::Fps;
use studio_video::clip::{ClipInfo, ClipSource, ClipVideo, VideoDecoder};
use studio_video::engine::Engine;
use studio_video::gpu_for_tests;
use studio_video::program::Program;
use studio_video::record::{MemoryFactory, MemoryStore};
use studio_video::sources::VideoSource;
use studio_video::Frame;

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const PORTRAIT: (u32, u32) = (90, 160);

/// A portrait phone video: red on the left half, blue on the right, 30 pictures a second.
struct Portrait {
    at: u64,
}
impl VideoDecoder for Portrait {
    fn seek(&mut self, to_us: u64) {
        self.at = to_us * 30 / 1_000_000;
    }
    fn next(&mut self) -> Option<Frame> {
        let (w, h) = PORTRAIT;
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..h {
            for x in 0..w {
                rgba.extend_from_slice(if x < w / 2 { &RED } else { &BLUE });
            }
        }
        let f = Frame::new(w, h, rgba, self.at * 1_000_000 / 30);
        self.at += 1;
        if self.at > 300 {
            return None;
        }
        Some(f)
    }
}

fn clip() -> (ClipSource, std::sync::Arc<studio_video::clip::ClipPosition>) {
    let info = ClipInfo {
        duration_us: 10_000_000,
        width: PORTRAIT.0,
        height: PORTRAIT.1,
        fps: 30.0,
        has_video: true,
        has_audio: false,
        rotation: 0,
    };
    let v = ClipVideo::new(Box::new(Portrait { at: 0 }), info, None);
    // Wait for the decoder (a condition, not a speed: the checks below do not depend on how long
    // this takes).
    let until = Instant::now() + Duration::from_secs(60);
    while v.buffered() < 5 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(v.buffered() >= 5, "the decoder made no pictures");
    ClipSource::new(v, "clip")
}

#[test]
fn a_portrait_clip_reaches_the_compositor_at_its_own_size() {
    let (mut src, pos) = clip();
    pos.set(0, true);
    let f = src.poll(0).expect("a picture at the start");
    assert_eq!(
        (f.width, f.height),
        PORTRAIT,
        "the picture was resized on the CPU"
    );
    // the same picture, pixel for pixel: no filtering, no bars
    assert_eq!(f.pixel(0, 0), RED);
    assert_eq!(f.pixel(PORTRAIT.0 - 1, PORTRAIT.1 - 1), BLUE);
}

#[test]
fn a_portrait_clip_on_air_is_shown_whole_and_every_tick_makes_a_picture() {
    let Some(gpu) = gpu_for_tests() else { return };
    let mut p = Project::new("t");
    p.canvas.width = 320;
    p.canvas.height = 180;
    p.fps = Fps::F30;
    p.sources.push(Source {
        id: "clip".into(),
        name: "Clip".into(),
        kind: SourceKind::Media {
            path: "/x.mp4".into(),
            looped: false,
            start_at_us: 0,
            end_at_us: None,
            volume: 1.0,
            audio: false,
            on_end: Default::default(),
            play_on_take: true,
        },
    });
    p.scenes.push(Scene {
        id: "clip".into(),
        name: "Clip".into(),
        layers: vec![Layer::full("clip")],
    });
    let mut eng = Engine::new(Studio::new(p), Program::new(gpu, 320, 180));
    let (src, pos) = clip();
    eng.add_source("clip", Box::new(src));
    eng.studio.switch(0, "clip", None, Origin::Manual).unwrap();
    pos.set(0, true);
    eng.tick(0).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::default();
    let prepared = eng
        .prepare_recording(dir.path(), Box::new(MemoryFactory(store.clone())), None)
        .unwrap();
    eng.begin_recording(prepared, 1_000_000).unwrap();
    const TICKS: u64 = 60;
    for n in 0..TICKS {
        let t = 1_000_000 + Fps::F30.time_of(n + 1);
        pos.set(Fps::F30.time_of(n + 1), true);
        eng.tick(t).unwrap();
    }
    eng.stop_recording(1_000_000 + Fps::F30.time_of(TICKS + 1))
        .unwrap();
    let program = store
        .paths()
        .into_iter()
        .find(|p| p.to_string_lossy().contains("program"))
        .expect("a program file");
    let frames = store.frames(&program);
    // one picture per tick, on the tick's time: no gap longer than one picture period
    assert!(frames.len() as u64 >= TICKS, "{} pictures", frames.len());
    let period = Fps::F30.time_of(1) + 1;
    for w in frames.windows(2) {
        assert!(
            w[1].pts - w[0].pts <= period,
            "a gap of {} us between pictures",
            w[1].pts - w[0].pts
        );
    }
    // the clip is shown whole, upright and centred: pillars at the sides, red left of the
    // middle, blue right of it (90x160 in 320x180 is 101 pixels wide)
    let last = frames.last().unwrap();
    let (w, h) = (last.width, last.height);
    let dark = |p: [u8; 4]| p[0] < 30 && p[1] < 30 && p[2] < 30;
    assert!(dark(last.pixel(w / 10, h / 2)), "left pillar");
    assert!(dark(last.pixel(w - w / 10, h / 2)), "right pillar");
    let l = last.pixel(w / 2 - w / 16, h / 2);
    let r = last.pixel(w / 2 + w / 16, h / 2);
    assert!(l[0] > 200 && l[2] < 60, "red left of the middle: {l:?}");
    assert!(r[2] > 200 && r[0] < 60, "blue right of the middle: {r:?}");
}
