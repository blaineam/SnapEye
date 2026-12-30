//! A picture and the sound made at the same moment are at the same moment in the recording, whatever
//! each took to reach the host: measured on what the recorder writes (the picture's time and the
//! sound's position in the file), on a virtual clock.
//!
//! The world: at 3.0 s a flash is captured by the camera and a beep by the microphone. The camera's
//! picture reaches the host `cam_ms` after it was captured; the microphone hands over its sound in
//! buffers of 100 ms, the last of the buffer's sound `mic_ms` old when the buffer is complete. The
//! host does what the app does (`studio_host::sync`: the capture times the shells give, the age of
//! the sound when it is mixed, the pictures held as long; the engine's mixer in follow mode; the
//! recorder steering the sound), and the file is read back. Before capture times were used both
//! were stamped on arrival and the program was made of whatever had arrived: the sound lagged the
//! picture by the difference of the two paths (about 100 ms with a camera of 40 ms and a phone's
//! microphone buffers), and a different amount for every phone, route and load.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use studio_audio::mixer::{Bus, Channel};
use studio_audio_rt::engine::Engine;
use studio_core::audio_track::AudioBlock;
use studio_core::time::Fps;
use studio_host::sync::{picture_latency_us, smooth_picture_age, InputClock};
use studio_video::record::{FrameSink, IsoRecorder, RecordError, SinkFactory};
use studio_video::sources::{PushSource, VideoSource};
use studio_video::Frame;

const RATE: u64 = 48_000;
const BLOCK: usize = 1600;
/// The picture period of a 30 fps program, as the host's clock counts it.
const PERIOD: u64 = 33_333;
/// The moment of the flash and the beep: a whole number of picture periods.
const WORLD: u64 = 90 * PERIOD;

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

/// How the shell's time for a microphone buffer is to be read.
#[derive(Clone, Copy, PartialEq)]
enum Said {
    /// The time of the buffer's first sample (what the system documents).
    FirstSample,
    /// The time the buffer was delivered (the age the shell says is only the input's latency).
    Delivery,
}

/// A world with the awkward things a phone has: the microphone's hardware latency, buffers of
/// 4800 frames, a camera whose pictures take 60 to 120 ms and vary, ticks that are not on time,
/// and a stretch where the mixer's turns do not come at all (its queue then holds more, and it
/// catches up).
#[derive(Clone)]
struct World {
    cam_us: u64,
    cam_jitter_us: u64,
    mic_us: u64,
    /// `AVAudioSession.inputLatency`: the sound was in the air this long before the buffer's stamp.
    input_latency_us: u64,
    said: Said,
    tick_jitter_us: u64,
    /// The mixer's turns between these show-clock times (µs) do not come.
    stall: Option<(u64, u64)>,
    /// The person's "Mic delay" in ms.
    trim_ms: i32,
    compensate: bool,
}

impl World {
    fn plain(cam_us: u64, mic_us: u64, compensate: bool) -> World {
        World {
            cam_us,
            cam_jitter_us: 0,
            mic_us,
            input_latency_us: 0,
            said: Said::FirstSample,
            tick_jitter_us: 0,
            stall: None,
            trim_ms: 0,
            compensate,
        }
    }
}

/// A fixed pseudo-random sequence (a test must not depend on luck).
fn jitter(seed: &mut u64, max: u64) -> i64 {
    if max == 0 {
        return 0;
    }
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    (*seed % (2 * max + 1)) as i64 - max as i64
}

fn record(cam_us: u64, mic_us: u64, compensate: bool) -> (f64, f64) {
    record_world(&World::plain(cam_us, mic_us, compensate))
}

/// Record the world described above for 6 s. Returns where the recording puts the flash (the
/// time of the first bright picture) and the beep (the position of its first sample), in ms.
/// `compensate` false is the old behaviour: nothing held.
fn record_world(w: &World) -> (f64, f64) {
    let (cam_us, mic_us, compensate) = (w.cam_us, w.mic_us, w.compensate);
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let cap = Arc::new(Mutex::new(Capture::default()));
    let dir = tempfile::tempdir().unwrap();
    let mut iso = IsoRecorder::start(
        dir.path(),
        0,
        Fps::F30,
        (4, 4),
        Box::new(CapFactory(cap.clone())),
        true,
    )
    .unwrap();
    iso.open_program((4, 4)).unwrap();
    let audio = iso.audio_sinks(&[]);
    iso.begin(0);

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
    e.start_audio_recording(Some(audio.program), BTreeMap::new(), base);

    let (mut cam, handle) = PushSource::new("cam");
    let mut q: VecDeque<f32> = VecDeque::new();
    let mut clock = InputClock::default();
    clock.set_trim_ms(w.trim_ms);
    let mut audio_done = 0u64;
    let mut shown_bright = false;
    let mut pic_age: Option<u64> = None;

    // Everything that happens, in time order (ties: arrivals before the tick that wants them).
    let mut events: Vec<(u64, u8, Event)> = Vec::new();
    for j in 0..200u64 {
        let captured = j * PERIOD;
        let arrive = (captured + cam_us) as i64 + jitter(&mut seed, w.cam_jitter_us);
        events.push((
            arrive.max(captured as i64) as u64,
            0,
            Event::Camera(captured),
        ));
    }
    for b in 0..60u64 {
        // buffer b: world [100 ms * b, 100 ms * (b + 1)), complete at its end, and handed over
        // mic_us later (the last of its sound is that old then)
        events.push(((b + 1) * 100_000 + mic_us, 0, Event::Mic(b)));
    }
    for k in 1..=180u64 {
        let at = (k * PERIOD) as i64 + jitter(&mut seed, w.tick_jitter_us);
        let at = at.max(0) as u64;
        if w.stall.is_some_and(|(a, b)| at >= a && at < b) {
            continue;
        }
        events.push((at, 1, Event::Tick));
    }
    events.sort_by_key(|e| (e.0, e.1));

    for (t, _, ev) in events {
        *now_us.lock().unwrap() = t;
        match ev {
            Event::Camera(captured) => {
                // A flash: bright when the flash moment is inside this picture's period.
                let bright = captured <= WORLD && WORLD < captured + PERIOD;
                let px = if bright { 255 } else { 10 };
                let f = Frame::solid(4, 4, [px, px, px, 255], t);
                handle.set_frame_captured(f, captured);
                pic_age = Some(smooth_picture_age(pic_age, t - captured));
            }
            Event::Mic(b) => {
                let first = b * 4800;
                let samples: Vec<f32> = (0..4800u64)
                    .map(|i| {
                        let n = first + i;
                        let mut v = 0.05
                            * (n as f32 * 2.0 * std::f32::consts::PI * 300.0 / RATE as f32).sin();
                        // the sound of the world's moment is digitised the input's latency later
                        let onset = (WORLD + w.input_latency_us) * RATE / 1_000_000;
                        if n >= onset && n < onset + 2400 {
                            v += 0.8
                                * ((n - onset) as f32 * 2.0 * std::f32::consts::PI * 1000.0
                                    / RATE as f32)
                                    .sin();
                        }
                        v
                    })
                    .collect();
                // the buffer's first sample is stamped 100 ms + mic_us before it was handed over, and the shell
                // adds the input's latency (the sound was in the air that long before the stamp)
                let said = match w.said {
                    Said::FirstSample => 100_000 + mic_us + w.input_latency_us,
                    Said::Delivery => w.input_latency_us,
                };
                clock.feed(&mut q, &samples, t as i64, said as i64);
            }
            Event::Tick => {
                // The picture: the engine polls the source for this tick.
                if compensate {
                    handle.set_hold(picture_latency_us([&clock], 0), PERIOD / 2);
                }
                if let Some(f) = cam.poll(t) {
                    shown_bright = f.rgba[0] > 200;
                }
                let px = if shown_bright { 255 } else { 10 };
                // The sound, as the host's loop mixes it: a block per 1600 frames of the show clock.
                let target = t * 48 / 1000;
                while audio_done + BLOCK as u64 <= target {
                    let block_us = (audio_done * 1000 / 48) as i64;
                    if compensate {
                        clock.delay_to(
                            &mut q,
                            pic_age.map_or(0, |a| a + studio_host::sync::TICK_WAIT_US),
                        );
                    }
                    let b = clock.take_block(&mut q, BLOCK, block_us);
                    *now_us.lock().unwrap() = block_us as u64;
                    e.process_follow(&[("mic1", &b)], BLOCK, 0);
                    audio_done += BLOCK as u64;
                }
                if compensate {
                    // as the host does after the mixer's turn: stale sound is let go
                    let wanted = studio_host::sync::wanted_sound_age_us(pic_age.unwrap_or(0), 0);
                    clock.heal(&mut q, (audio_done * 1000 / 48) as i64, wanted);
                }
                *now_us.lock().unwrap() = t;
                iso.tick_audio(t).unwrap();
                iso.program_frame(&Frame::solid(4, 4, [px, px, px, 255], t))
                    .unwrap();
            }
        }
    }
    e.stop_audio_recording().unwrap();
    iso.tick_audio(181 * PERIOD).unwrap();
    drop(iso);
    let c = Arc::try_unwrap(cap).ok().unwrap().into_inner().unwrap();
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
    (flash, beep)
}

/// Camera and microphone paths of very different speeds: (picture's delay, the sound's extra
/// delay after its buffer is complete), in microseconds.
const PATHS: [(u64, u64); 5] = [
    (40_000, 25_000),
    (110_000, 25_000),
    (40_000, 90_000),
    (70_000, 0),
    (25_000, 60_000),
];

#[test]
fn a_flash_and_a_beep_made_together_are_together_in_the_recording_whatever_each_took_to_arrive() {
    let mut offsets = Vec::new();
    for (cam, mic) in PATHS {
        let (flash, beep) = record(cam, mic, true);
        let offset = beep - flash;
        eprintln!("camera {cam} us, microphone {mic} us: flash at {flash:.1} ms, beep at {beep:.1} ms, offset {offset:.1} ms");
        assert!(
            offset.abs() < 20.0,
            "camera {cam} us, microphone {mic} us: the beep is {offset:.1} ms from the flash"
        );
        offsets.push(offset);
    }
    let (lo, hi) = offsets
        .iter()
        .fold((f64::MAX, f64::MIN), |(l, h), o| (l.min(*o), h.max(*o)));
    assert!(
        hi - lo < 20.0,
        "adding skew to the arrival times moved the recorded offset: {lo:.1} to {hi:.1} ms"
    );
}

#[test]
fn without_the_capture_times_the_offset_is_the_difference_of_the_two_paths() {
    // The old behaviour, for the record: nothing held, everything stamped on arrival. The sound
    // is later than the picture by about the buffer's 100 ms plus the sound's extra delay, less
    // the picture's. This is what the test above would find without the change.
    for (cam, mic, expect) in [(25_000u64, 90_000u64, 100.0f64), (140_000, 25_000, -100.0)] {
        let (flash, beep) = record(cam, mic, false);
        let offset = beep - flash;
        eprintln!("uncompensated: camera {cam} us, microphone {mic} us: offset {offset:.1} ms");
        assert!(
            (offset - expect).abs() < 40.0 && offset.abs() > 25.0,
            "expected an offset near {expect} ms without capture times, got {offset:.1}"
        );
    }
}

/// A phone: 4800-frame buffers, an input latency of 20 ms, a camera of 60 to 120 ms that varies by
/// 8 ms, ticks off by up to 6 ms, and the mixer's turns missing for 200 ms at 1.2 s (the input's
/// queue is then 200 ms deeper for a while, and the model has to follow it).
fn phone(cam_us: u64, mic_us: u64) -> World {
    World {
        cam_us,
        cam_jitter_us: 8_000,
        mic_us,
        input_latency_us: 20_000,
        said: Said::FirstSample,
        tick_jitter_us: 6_000,
        stall: Some((1_200_000, 1_400_000)),
        trim_ms: 0,
        compensate: true,
    }
}

#[test]
fn a_phone_with_tap_bursts_input_latency_jitter_and_a_stalled_mixer_keeps_flash_and_beep_together()
{
    for (cam, mic) in [
        (60_000, 10_000),
        (120_000, 10_000),
        (90_000, 40_000),
        (60_000, 0),
    ] {
        let (flash, beep) = record_world(&phone(cam, mic));
        let offset = beep - flash;
        eprintln!("phone: camera {cam} us, microphone {mic} us: offset {offset:.1} ms");
        assert!(
            offset.abs() < 20.0,
            "camera {cam} us, microphone {mic} us: the beep is {offset:.1} ms from the flash"
        );
    }
}

#[test]
fn a_buffer_time_that_is_its_delivery_time_does_not_leave_the_sound_a_whole_buffer_late() {
    // The shell's stamp for a buffer is taken as the time of its first sample. If it were the time the
    // buffer was handed over, the sound would be said to be only the input's latency old when it is
    // 100 ms (the buffer) and more old: the pictures would wait 100 ms too little and the sound would
    // be heard 100 ms after the picture. The whole buffer is here, so its first sample is at least its
    // length old; the host knows that whatever the shell says.
    for cam in [60_000u64, 120_000] {
        let mut w = phone(cam, 10_000);
        w.said = Said::Delivery;
        // (the shell's own latency is added on its side, after its floor: see `CaptureAge`; here the
        // host's floor alone is tested, with a microphone whose latency is nil)
        w.input_latency_us = 0;
        let (flash, beep) = record_world(&w);
        let offset = beep - flash;
        eprintln!("delivery-time stamp: camera {cam} us: offset {offset:.1} ms");
        assert!(
            offset.abs() < 20.0,
            "camera {cam} us: with a delivery-time stamp the beep is {offset:.1} ms from the flash"
        );
    }
}

#[test]
fn the_mic_delay_trim_moves_the_sound_against_the_picture_by_what_the_person_asks() {
    let base = {
        let (f, b) = record_world(&phone(90_000, 25_000));
        b - f
    };
    for trim in [-300, -120, 80, 250, 500] {
        let mut w = phone(90_000, 25_000);
        w.trim_ms = trim;
        let (flash, beep) = record_world(&w);
        let moved = (beep - flash) - base;
        eprintln!("trim {trim} ms: moved {moved:.1} ms (base {base:.1})");
        assert!(
            (moved - f64::from(trim)).abs() < 36.0,
            "a trim of {trim} ms moved the sound {moved:.1} ms against the picture"
        );
    }
}
