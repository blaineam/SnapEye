//! The sound stays with the picture in every recording that follows a stretch where the host's turns
//! did not come (opening a large video file takes the tick for seconds on a phone), measured on what
//! the recorder writes, on a virtual clock.
//!
//! Owner report, build .31x on an iPhone: recordings were in step until a 4K video from the Photos
//! library was loaded into a stage; selecting the stage glitched the sound for a second, and then the
//! voice lagged the front camera in every later recording, with the video gone, until the app was quit
//! and opened again. **Cause:** the mixer takes sound from each input's queue as fast as the microphone
//! fills it, so a queue that is deep stays that deep. During the stall the microphone kept filling the
//! queue (up to its one-second bound) and no block was taken; with no recording running the host then
//! mixes three blocks a turn and gives the rest up, which does not touch the queue. The sound in the
//! queue was a second old, every later buffer waited behind it, the pictures wait at most 400 ms for
//! the sound, and the voice was heard 600 ms late in every recording, preview or not, for as long as
//! the engine ran. The same harness as `sync_recorded.rs`, with a preview first, a stall in it, and a
//! recording after.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use studio_audio::mixer::{Bus, Channel};
use studio_audio_rt::engine::Engine;
use studio_core::audio_track::AudioBlock;
use studio_core::time::Fps;
use studio_host::audio_catch_up;
use studio_host::sync::{picture_latency_us, smooth_picture_age, wanted_sound_age_us, InputClock};
use studio_video::record::{FrameSink, IsoRecorder, RecordError, SinkFactory};
use studio_video::sources::{PushSource, VideoSource};
use studio_video::Frame;

const RATE: u64 = 48_000;
const BLOCK: usize = 1600;
const PERIOD: u64 = 33_333;
/// The recording starts here (a whole number of picture periods after the start of the preview).
const T_REC: u64 = 240 * PERIOD;
/// The flash and the beep, three seconds into the recording.
const WORLD: u64 = T_REC + 90 * PERIOD;
const END: u64 = WORLD + 90 * PERIOD;

#[derive(Default)]
struct Capture {
    pictures: Vec<(u64, u8)>,
    sound: Vec<f32>,
}
struct CapSink(Arc<Mutex<Capture>>);
impl FrameSink for CapSink {
    fn write(&mut self, f: &Frame) -> Result<(), RecordError> {
        let top = f.rgba.chunks(4).map(|p| p[0]).max().unwrap_or(0);
        self.0.lock().unwrap().pictures.push((f.pts, top));
        Ok(())
    }
    fn write_audio(&mut self, b: &AudioBlock) -> Result<(), RecordError> {
        let mut c = self.0.lock().unwrap();
        c.sound
            .extend(b.samples.chunks(usize::from(b.channels)).map(|f| f[0]));
        Ok(())
    }
    fn carries_audio(&self) -> bool {
        true
    }
    fn finish(self: Box<Self>) -> Result<u64, RecordError> {
        Ok(0)
    }
}
struct CapFactory(Arc<Mutex<Capture>>);
impl SinkFactory for CapFactory {
    fn create(
        &mut self,
        _: &std::path::Path,
        _: u32,
        _: u32,
        _: Fps,
    ) -> Result<Box<dyn FrameSink>, RecordError> {
        Ok(Box::new(CapSink(self.0.clone())))
    }
}

enum Event {
    Camera(u64),
    Mic(u64),
    Tick,
}

#[derive(Clone)]
struct World {
    /// The picture's trip and the sound's extra trip after its buffer is complete, µs.
    cam_us: u64,
    mic_us: u64,
    /// The host's turns do not come between these show-clock times (µs): it is opening a large file.
    stall: Option<(u64, u64)>,
    /// The cameras' pictures made during the stall reach the host only when it ends (the app's
    /// own threads were as busy as the host's).
    pictures_late: bool,
    /// What the host does about it: false is the code before the fix.
    healing: bool,
}

/// Preview from 0, the stall, a recording from `T_REC`. Returns where the recording puts the flash
/// and the beep, in ms from its start.
fn record_after(w: &World) -> (f64, f64) {
    let cap = Arc::new(Mutex::new(Capture::default()));
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::new(
        RATE as u32,
        vec![Channel::new("mic1", "Host", "program")],
        vec![Bus::new("program", "Program")],
        "program",
    );
    e.mixer().bus_mut("program").unwrap().soft_clip_knee = None;
    let base = Instant::now();
    let now_us = Arc::new(Mutex::new(0u64));
    {
        let n = now_us.clone();
        e.set_audio_clock(move || base + Duration::from_micros(*n.lock().unwrap()));
    }
    let (mut cam, handle) = PushSource::new("cam");
    let mut q: VecDeque<f32> = VecDeque::new();
    let mut clock = InputClock::default();
    let mut audio_done = 0u64;
    let mut shown_bright = false;
    let mut pic_age: Option<u64> = None;
    let mut iso: Option<IsoRecorder> = None;
    let mut worst_queue_ms = 0u64;

    let mut events: Vec<(u64, u8, Event)> = Vec::new();
    let (s0, s1) = w.stall.unwrap_or((u64::MAX, u64::MAX));
    for j in 0..(END / PERIOD + 4) {
        let captured = j * PERIOD;
        let mut arrive = captured + w.cam_us;
        if w.pictures_late && captured >= s0 && captured < s1 {
            arrive = arrive.max(s1);
        }
        events.push((arrive, 0, Event::Camera(captured)));
    }
    for b in 0..(END / 100_000 + 2) {
        events.push(((b + 1) * 100_000 + w.mic_us, 0, Event::Mic(b)));
    }
    let mut k = 1;
    while k * PERIOD <= END + 4 * PERIOD {
        let at = k * PERIOD;
        if !(at >= s0 && at < s1) {
            events.push((at, 1, Event::Tick));
        }
        k += 1;
    }
    events.sort_by_key(|e| (e.0, e.1));

    for (t, _, ev) in events {
        *now_us.lock().unwrap() = t;
        match ev {
            Event::Camera(captured) => {
                let bright = captured <= WORLD && WORLD < captured + PERIOD;
                let px = if bright { 255 } else { 10 };
                handle.set_frame_captured(Frame::solid(4, 4, [px, px, px, 255], t), captured);
                pic_age = Some(smooth_picture_age(pic_age, t - captured));
            }
            Event::Mic(b) => {
                let first = b * 4800;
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
                clock.feed(&mut q, &samples, t as i64, (100_000 + w.mic_us) as i64);
                worst_queue_ms = worst_queue_ms.max(q.len() as u64 * 1000 / RATE);
            }
            Event::Tick => {
                let recording = iso.is_some();
                if !recording && t >= T_REC {
                    // the recording starts on this turn
                    let mut r = IsoRecorder::start(
                        dir.path(),
                        T_REC,
                        Fps::F30,
                        (4, 4),
                        Box::new(CapFactory(cap.clone())),
                        true,
                    )
                    .unwrap();
                    r.open_program((4, 4)).unwrap();
                    let sinks = r.audio_sinks(&[]);
                    r.begin(T_REC);
                    e.start_audio_recording(
                        Some(sinks.program),
                        BTreeMap::new(),
                        base + Duration::from_micros(T_REC),
                    );
                    iso = Some(r);
                    if w.healing {
                        // the first block of the recording begins at or after its time zero
                        if audio_done < t * 48 / 1000 {
                            audio_done = (t * 48 / 1000).div_ceil(1600) * 1600;
                        }
                        let wanted = wanted_sound_age_us(pic_age.take().unwrap_or(0), 0);
                        let r = clock.remeasure(&mut q, (audio_done * 1000 / 48) as i64, wanted);
                        eprintln!("recording starts: {r:?}");
                    }
                }
                let recording = iso.is_some();
                handle.set_hold(picture_latency_us([&clock], 0), PERIOD / 2);
                if let Some(f) = cam.poll(t) {
                    shown_bright = f.rgba[0] > 200;
                }
                let px = if shown_bright { 255 } else { 10 };
                let target = t * 48 / 1000;
                let plan = audio_catch_up(audio_done, target, recording);
                for _ in 0..plan.run {
                    let block_us = (audio_done * 1000 / 48) as i64;
                    clock.delay_to(&mut q, wanted_sound_age_us(pic_age.unwrap_or(0), 0));
                    let b = clock.take_block(&mut q, BLOCK, block_us);
                    if recording {
                        // as the host does: the wall clock is now, and the block says how far behind it is
                        e.process_follow(&[("mic1", &b)], BLOCK, target.saturating_sub(audio_done));
                    } else {
                        e.process(&[("mic1", &b)], BLOCK);
                    }
                    audio_done += BLOCK as u64;
                }
                if plan.skip > 0 {
                    audio_done += plan.skip;
                    e.skip_audio_frames(plan.skip);
                }
                if w.healing {
                    let wanted = wanted_sound_age_us(pic_age.unwrap_or(0), 0);
                    clock.heal(&mut q, (audio_done * 1000 / 48) as i64, wanted);
                }
                *now_us.lock().unwrap() = t;
                if let Some(r) = iso.as_mut() {
                    r.tick_audio(t).unwrap();
                    r.program_frame(&Frame::solid(4, 4, [px, px, px, 255], t))
                        .unwrap();
                }
            }
        }
    }
    e.stop_audio_recording().unwrap();
    if let Some(r) = iso.as_mut() {
        r.tick_audio(END + 5 * PERIOD).unwrap();
    }
    drop(iso);
    let c = Arc::try_unwrap(cap).ok().unwrap().into_inner().unwrap();
    // the picture's time in the file is counted from the recording's origin
    let flash = c
        .pictures
        .iter()
        .find(|p| p.1 > 200)
        .expect("a bright picture")
        .0 as f64
        / 1000.0;
    let beep = c
        .sound
        .iter()
        .position(|v| v.abs() > 0.3)
        .expect("a beep in the sound") as f64
        * 1000.0
        / RATE as f64;
    eprintln!("worst queue {worst_queue_ms} ms, flash at {flash:.1} ms, beep at {beep:.1} ms");
    (flash, beep)
}

fn offset(w: &World) -> f64 {
    let (flash, beep) = record_after(w);
    // the picture's time is on the show clock; the sound's position is from the start of the recording
    beep - (flash
        - if flash > T_REC as f64 / 1000.0 {
            T_REC as f64 / 1000.0
        } else {
            0.0
        })
}

fn world(stall: Option<(u64, u64)>, pictures_late: bool, healing: bool) -> World {
    World {
        cam_us: 80_000,
        mic_us: 20_000,
        stall,
        pictures_late,
        healing,
    }
}

#[test]
fn without_a_stall_the_recording_is_in_step() {
    let o = offset(&world(None, false, true));
    assert!(
        o.abs() < 20.0,
        "no stall: the beep is {o:.1} ms from the flash"
    );
}

#[test]
fn a_recording_after_a_long_stall_in_the_preview_is_in_step() {
    for (stall, late) in [
        (Some((2_000_000, 3_500_000)), false),
        (Some((2_000_000, 3_500_000)), true),
        (Some((1_000_000, 1_400_000)), false),
        (Some((3_000_000, 7_000_000)), true),
    ] {
        let o = offset(&world(stall, late, true));
        assert!(
            o.abs() < 20.0,
            "stall {stall:?}, pictures late {late}: the beep is {o:.1} ms from the flash"
        );
    }
}

#[test]
fn before_the_fix_the_voice_stayed_behind_for_every_recording_after_the_stall() {
    // The old behaviour, for the record: the queue keeps what it held when the turns came back.
    let o = offset(&world(Some((2_000_000, 3_500_000)), false, false));
    assert!(
        o > 150.0,
        "expected the voice well behind the picture without the fix, got {o:.1} ms"
    );
}
