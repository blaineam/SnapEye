//! A preview, then a stretch where the host's turns do not come (a large video is being opened),
//! then a recording: the sound of the recording is within 20 ms of the picture, and the operator's
//! own view shows the newest picture the camera made (less than two pictures behind the newest that
//! arrived) throughout, before, during and after the recording.
//!
//! The two fixes that meet here: the pictures are held to meet the sound only while something takes
//! the program (`sync::program_hold_us`; in the preview there is no hold, the view is drawn from
//! the newest pictures) and the sound's queue is let go of what the stall made stale and measured
//! afresh when the recording starts (`InputClock::heal`, `remeasure`), which must work with the hold
//! off. A virtual clock, the real video engine and the real audio engine, the host's own helpers
//! called in the host's order (`lib.rs`, the tick thread); the recorder's files are read back.
//!
//! The flash is in the green of a picture, the picture's number in its red (as `preview_age.rs`).
//! Needs a graphics adapter: without one it fails, loudly, unless `STUDIO_ALLOW_NO_GPU=1`.

#![cfg(not(windows))]

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use studio_audio::mixer::{Bus, Channel};
use studio_audio_rt::engine::Engine as AudioEngine;
use studio_core::audio_track::AudioBlock;
use studio_core::edit::Origin;
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::studio::Studio;
use studio_core::time::Fps;
use studio_host::audio_catch_up;
use studio_host::sync::{
    fold_picture_age, picture_latency_us, program_hold_us, wanted_sound_age_us, InputClock,
};
use studio_video::engine::Engine;
use studio_video::program::Program;
use studio_video::record::{FrameSink, RecordError, SinkFactory};
use studio_video::{gpu_required_for_tests, Frame};

const RATE: u64 = 48_000;
const BLOCK: usize = 1600;
const PERIOD: u64 = 33_333;
const CANVAS: (u32, u32) = (64, 36);
const VIEW: (u32, u32) = (32, 18);
const CAM_US: u64 = 60_000;
const MIC_US: u64 = 20_000;
/// The preview runs from 0; the turns stop here and come back later.
const STALL: (u64, u64) = (2_000_000, 3_500_000);
/// The recording starts at the first turn at or after this.
const T_REC: u64 = 150 * PERIOD;
/// The flash and the beep, three seconds into the recording, and the end.
const WORLD: u64 = T_REC + 90 * PERIOD;
const END: u64 = WORLD + 90 * PERIOD;

#[derive(Default)]
struct Capture {
    /// (pts, green at the centre) of each program picture written.
    pictures: Vec<(u64, u8)>,
    sound: Vec<f32>,
}
struct CapSink(Arc<Mutex<Capture>>, bool);
impl FrameSink for CapSink {
    fn write(&mut self, f: &Frame) -> Result<(), RecordError> {
        if self.1 {
            let i = (((f.height / 2) * f.width + f.width / 2) * 4) as usize;
            self.0.lock().unwrap().pictures.push((f.pts, f.rgba[i + 1]));
        }
        Ok(())
    }
    fn write_audio(&mut self, b: &AudioBlock) -> Result<(), RecordError> {
        if self.1 {
            let mut c = self.0.lock().unwrap();
            c.sound
                .extend(b.samples.chunks(usize::from(b.channels)).map(|f| f[0]));
        }
        Ok(())
    }
    fn carries_audio(&self) -> bool {
        self.1
    }
    fn finish(self: Box<Self>) -> Result<u64, RecordError> {
        Ok(0)
    }
}
struct CapFactory(Arc<Mutex<Capture>>);
impl SinkFactory for CapFactory {
    fn create(
        &mut self,
        path: &std::path::Path,
        _: u32,
        _: u32,
        _: Fps,
    ) -> Result<Box<dyn FrameSink>, RecordError> {
        let program = path.file_stem().is_some_and(|s| s == "program");
        Ok(Box::new(CapSink(self.0.clone(), program)))
    }
}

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

/// A picture captured at `captured`: its number in red, the flash in green.
fn picture(captured: u64, arrive: u64) -> Frame {
    let n = captured / PERIOD;
    let flash = captured <= WORLD && WORLD < captured + PERIOD;
    Frame::solid(
        CANVAS.0,
        CANVAS.1,
        [((n % 64) * 4) as u8, if flash { 255 } else { 10 }, 0, 255],
        arrive,
    )
}

fn number_at_center(f: &Frame) -> u64 {
    let i = (((f.height / 2) * f.width + f.width / 2) * 4) as usize;
    (f.rgba[i] as f64 / 4.0).round() as u64
}

/// Which parts of the fix are in force: all of them is the app.
#[derive(Clone, Copy)]
struct Parts {
    /// The operator's view is drawn from the newest pictures.
    fresh_view: bool,
    /// The queue is let go of stale sound (after each turn, and afresh at a recording's start).
    healing: bool,
    /// The pictures are held only while the program is taken (otherwise: always).
    hold_only_when_taken: bool,
}
const ALL: Parts = Parts {
    fresh_view: true,
    healing: true,
    hold_only_when_taken: true,
};

struct Recorded {
    /// Where the recording puts the flash and the beep, in ms from its start.
    flash_ms: f64,
    beep_ms: f64,
    /// How many pictures behind the newest that had arrived the view was, worst, over the preview
    /// before the stall, the turns after it, and the recording (the first turns after a stall,
    /// until the next picture has been drawn, excepted: a turn cannot show what it has not seen).
    worst_view_lag: u64,
}

fn run(parts: Parts) -> Option<Recorded> {
    let gpu = gpu_required_for_tests()?;
    let cap = Arc::new(Mutex::new(Capture::default()));
    let dir = tempfile::tempdir().unwrap();
    let mut eng = Engine::new(
        Studio::new(project()),
        Program::new(gpu, CANVAS.0, CANVAS.1),
    );
    let cam = eng.add_push_source("cam", "Camera");
    eng.studio.switch(0, "cam", None, Origin::Manual).unwrap();

    let mut audio = AudioEngine::new(
        RATE as u32,
        vec![Channel::new("mic1", "Host", "program")],
        vec![Bus::new("program", "Program")],
        "program",
    );
    audio.mixer().bus_mut("program").unwrap().soft_clip_knee = None;
    let base = Instant::now();
    let now_us = Arc::new(Mutex::new(0u64));
    {
        let n = now_us.clone();
        audio.set_audio_clock(move || base + Duration::from_micros(*n.lock().unwrap()));
    }

    let mut q: VecDeque<f32> = VecDeque::new();
    let mut clock = InputClock::default();
    let picture_age = std::sync::atomic::AtomicU64::new(0);
    let mut audio_done = 0u64;
    let mut latency = 0u64;
    let mut recording = false;
    let mut was_recording_audio = false;
    let mut worst_view_lag = 0u64;
    let mut sent = 0u64;

    let mut events: Vec<(u64, u8, u8, u64)> = Vec::new(); // (time, order, kind, arg)
    for j in 0..(END / PERIOD + 4) {
        events.push((j * PERIOD + CAM_US, 0, 0, j * PERIOD));
    }
    for b in 0..(END / 100_000 + 2) {
        events.push(((b + 1) * 100_000 + MIC_US, 0, 1, b));
    }
    let mut k = 1;
    while k * PERIOD <= END + 4 * PERIOD {
        let at = k * PERIOD;
        if !(at >= STALL.0 && at < STALL.1) {
            events.push((at, 1, 2, 0));
        }
        k += 1;
    }
    events.sort();
    let (mut last_turn_saw, mut stalled_since_picture) = (0u64, false);
    for (t, _, kind, arg) in events {
        *now_us.lock().unwrap() = t;
        match kind {
            0 => {
                cam.set_frame_captured(picture(arg, t), arg);
                fold_picture_age(&picture_age, t - arg);
                sent = arg / PERIOD + 1;
            }
            1 => {
                let first = arg * 4800;
                let samples: Vec<f32> = (0..4800u64)
                    .map(|i| {
                        let n = first + i;
                        let mut v = 0.05
                            * (n as f32 * 2.0 * std::f32::consts::PI * 300.0 / RATE as f32).sin();
                        let onset = WORLD * RATE / 1_000_000;
                        if n >= onset && n < onset + 2400 {
                            v += 0.8
                                * ((n - onset) as f32 * 2.0 * std::f32::consts::PI * 1000.0
                                    / RATE as f32)
                                    .sin();
                        }
                        v
                    })
                    .collect();
                clock.feed(&mut q, &samples, t as i64, (100_000 + MIC_US) as i64);
            }
            _ => {
                // the recording starts on this turn (the host's poll_recording, before the draw)
                if !recording && t >= T_REC {
                    let prepared = eng
                        .prepare_recording(dir.path(), Box::new(CapFactory(cap.clone())), None)
                        .unwrap();
                    eng.begin_recording(prepared, t).unwrap();
                    let sinks = eng.audio_sinks().unwrap();
                    audio.start_audio_recording(
                        Some(sinks.program),
                        BTreeMap::new(),
                        base + Duration::from_micros(t),
                    );
                    recording = true;
                }
                // what the host sets before every draw
                let taken = recording;
                eng.set_picture_latency(if parts.hold_only_when_taken {
                    program_hold_us(latency, taken)
                } else {
                    latency
                });
                eng.set_fresh_view(parts.fresh_view.then_some(VIEW));
                let out = eng.tick(t).unwrap();
                // how far behind the newest picture that had arrived is what the view shows
                if sent > 0 {
                    let newest = sent - 1;
                    let n = number_at_center(out.operator_view());
                    let mut shown = newest - newest % 64 + n;
                    if shown > newest {
                        shown = shown.saturating_sub(64);
                    }
                    let lag = newest - shown;
                    // the first turn after the turns stopped has not seen the pictures that came
                    // meanwhile (it draws what it was given when it began); the next one does
                    if stalled_since_picture {
                        stalled_since_picture = false;
                    } else if t > 1_000_000 {
                        worst_view_lag = worst_view_lag.max(lag);
                    }
                }
                if t > last_turn_saw + 2 * PERIOD {
                    stalled_since_picture = true;
                }
                last_turn_saw = t;

                // the sound phase of the turn
                let target = t * 48 / 1000;
                let recording_audio = audio.audio_recording();
                if recording_audio && !was_recording_audio {
                    let zero = t * 48 / 1000;
                    if audio_done < zero {
                        audio_done = zero.div_ceil(1600) * 1600;
                    }
                    if parts.healing {
                        let wanted = wanted_sound_age_us(
                            picture_age.swap(0, std::sync::atomic::Ordering::Relaxed),
                            0,
                        );
                        clock.remeasure(&mut q, (audio_done * 1000 / 48) as i64, wanted);
                    }
                }
                was_recording_audio = recording_audio;
                let plan = audio_catch_up(audio_done, target, recording_audio);
                for _ in 0..plan.run {
                    let block_us = (audio_done * 1000 / 48) as i64;
                    clock.delay_to(
                        &mut q,
                        wanted_sound_age_us(
                            picture_age.load(std::sync::atomic::Ordering::Relaxed),
                            0,
                        ),
                    );
                    let b = clock.take_block(&mut q, BLOCK, block_us);
                    if recording_audio {
                        audio.process_follow(
                            &[("mic1", &b)],
                            BLOCK,
                            target.saturating_sub(audio_done),
                        );
                    } else {
                        audio.process(&[("mic1", &b)], BLOCK);
                    }
                    audio_done += BLOCK as u64;
                }
                if plan.skip > 0 {
                    audio_done += plan.skip;
                    audio.skip_audio_frames(plan.skip);
                }
                if parts.healing {
                    let wanted = wanted_sound_age_us(
                        picture_age.load(std::sync::atomic::Ordering::Relaxed),
                        0,
                    );
                    clock.heal(&mut q, (audio_done * 1000 / 48) as i64, wanted);
                }
                latency = picture_latency_us([&clock], 0);
            }
        }
    }
    audio.stop_audio_recording().unwrap();
    eng.stop_recording(END).unwrap();
    let c = Arc::try_unwrap(cap).ok().unwrap().into_inner().unwrap();
    let first = c.pictures.first().expect("pictures in the file").0;
    let flash_ms = (c
        .pictures
        .iter()
        .find(|p| p.1 > 200)
        .expect("a bright picture in the recording")
        .0
        - first) as f64
        / 1000.0;
    let beep_ms = c
        .sound
        .iter()
        .position(|v| v.abs() > 0.3)
        .expect("a beep in the sound") as f64
        * 1000.0
        / RATE as f64;
    eprintln!(
        "flash at {flash_ms:.1} ms, beep at {beep_ms:.1} ms, worst view lag {worst_view_lag}"
    );
    Some(Recorded {
        flash_ms,
        beep_ms,
        worst_view_lag,
    })
}

#[test]
fn a_recording_after_a_preview_and_a_stall_is_in_step_and_the_view_stays_fresh() {
    let Some(r) = run(ALL) else { return };
    let offset = r.beep_ms - r.flash_ms;
    assert!(
        offset.abs() < 20.0,
        "the beep is {offset:.1} ms from the flash (flash {:.1}, beep {:.1})",
        r.flash_ms,
        r.beep_ms
    );
    assert!(
        r.worst_view_lag < 2,
        "the view was {} pictures behind the newest that had arrived",
        r.worst_view_lag
    );
}

// The same world with each part of the fix taken out: each makes this test fail for its own reason.

#[test]
fn without_the_fresh_view_the_view_trails_the_held_program() {
    let Some(r) = run(Parts {
        fresh_view: false,
        ..ALL
    }) else {
        return;
    };
    assert!(
        r.worst_view_lag >= 2,
        "expected the held program in the view, lag {}",
        r.worst_view_lag
    );
}

#[test]
fn without_the_trim_the_voice_trails_after_the_stall() {
    let Some(r) = run(Parts {
        healing: false,
        ..ALL
    }) else {
        return;
    };
    let offset = r.beep_ms - r.flash_ms;
    assert!(
        offset > 20.0,
        "expected the voice behind the picture, got {offset:.1} ms"
    );
}

#[test]
fn with_the_picture_hold_always_on_the_view_still_stays_fresh_and_the_recording_in_step() {
    // The hold is the recording's alone: with it on in the preview too (the old behaviour), the
    // fresh view and the trim still hold, so the two fixes do not lean on each other.
    let Some(r) = run(Parts {
        hold_only_when_taken: false,
        ..ALL
    }) else {
        return;
    };
    assert!((r.beep_ms - r.flash_ms).abs() < 20.0);
    assert!(r.worst_view_lag < 2);
}
