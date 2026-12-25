//! What a recording carries, measured on the recorded output itself: the sound has no click at a
//! block join, and a picture and the sound that belong together are still together in the file,
//! whatever the tick rate and wherever the recording's clock started.
//!
//! The host's recording path is driven as the host drives it: the audio runtime mixes blocks of
//! 1600 frames counted off the show clock (`process_follow`), the recorder takes the pictures and
//! steers the sound (`IsoRecorder`), and the sinks keep what a file would be given (picture time,
//! picture, sound samples). Everything runs on a virtual clock: no test here depends on how fast
//! the machine is.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use studio_audio::clip::ClipAudioSource;
use studio_audio::mixer::{Bus, Channel};
use studio_audio::track::MemoryAudio;
use studio_audio_rt::engine::Engine;
use studio_core::audio_track::AudioBlock;
use studio_core::time::Fps;
use studio_video::record::{FrameSink, IsoRecorder, RecordError, SinkFactory};
use studio_video::Frame;

const RATE: u64 = 48_000;
const BLOCK: usize = 1600;

fn engine() -> Engine {
    let mut e = Engine::new(
        RATE as u32,
        vec![Channel::new("mic1", "Host", "program")],
        vec![Bus::new("program", "Program")],
        "program",
    );
    e.mixer().bus_mut("program").unwrap().soft_clip_knee = None;
    e
}

struct Tone(f32, f32);
impl ClipAudioSource for Tone {
    fn read(&mut self, start: u64, out: &mut [f32]) -> usize {
        for i in 0..out.len() / 2 {
            let v = self.1
                * ((start + i as u64) as f32 * 2.0 * std::f32::consts::PI * self.0 / RATE as f32)
                    .sin();
            out[i * 2] = v;
            out[i * 2 + 1] = v;
        }
        out.len() / 2
    }
    fn duration_frames(&self) -> u64 {
        u64::MAX / 4
    }
}

/// The largest miss of a straight-line guess from the two samples before it: about 0.01 for the
/// tones used here, a zero or a dropped sample in them is 0.2 or more.
fn worst_jump(x: &[f32]) -> (f32, usize) {
    (2..x.len())
        .map(|i| ((x[i] - (2.0 * x[i - 1] - x[i - 2])).abs(), i))
        .fold((0.0, 0), |a, b| if b.0 > a.0 { b } else { a })
}

/// The show clock at block `k`, as the host holds it: whole microseconds, from an arbitrary start.
fn show_us(phase_us: u64, k: u64) -> u64 {
    phase_us + k * BLOCK as u64 * 1_000_000 / RATE
}

struct Clock {
    base: Instant,
    now_us: Arc<Mutex<u64>>,
}
impl Clock {
    fn new() -> Clock {
        Clock {
            base: Instant::now(),
            now_us: Arc::default(),
        }
    }
    fn install(&self, e: &mut Engine) {
        let (b, n) = (self.base, self.now_us.clone());
        e.set_audio_clock(move || b + Duration::from_micros(*n.lock().unwrap()));
    }
    fn set(&self, us: u64) {
        *self.now_us.lock().unwrap() = us;
    }
}

/// Start times that differ by a few microseconds, which is what decides where the rounding of a
/// block's time into whole microseconds lands; a large one as well.
fn phases() -> Vec<u64> {
    (0..60u64).chain(5_000_000..5_000_060).collect()
}

#[test]
fn the_recorded_sound_has_no_click_at_any_block_join_for_any_start_time() {
    for phase in phases() {
        let mut e = engine();
        e.add_clip("clip", "Clip", Box::new(Tone(1000.0, 0.5)))
            .unwrap();
        let clock = Clock::new();
        clock.install(&mut e);
        let program = MemoryAudio::default();
        clock.set(phase);
        e.start_audio_recording(Some(Box::new(program.clone())), BTreeMap::new(), clock.base);
        e.clip_play("clip");
        // The host's tick: a block per 1600 frames of the show clock; a slow tick (every fifth)
        // mixes three at once, as the host does to catch up.
        let mic: Vec<f32> = (0..BLOCK * 150)
            .map(|i| 0.3 * (i as f32 * 2.0 * std::f32::consts::PI * 600.0 / RATE as f32).sin())
            .collect();
        let mut k = 0u64;
        while k < 150 {
            let run = if (k / 3) % 5 == 4 { 3 } else { 1 };
            for _ in 0..run.min(150 - k) {
                clock.set(show_us(phase, k));
                let b = &mic[k as usize * BLOCK..][..BLOCK];
                e.process_follow(&[("mic1", b)], BLOCK, 0);
                k += 1;
            }
        }
        e.stop_audio_recording().unwrap();
        let left: Vec<f32> = program.samples().chunks(2).map(|f| f[0]).collect();
        assert!(
            left.len() >= 150 * BLOCK - 2,
            "phase {phase}: {}",
            left.len()
        );
        let (worst, at) = worst_jump(&left[BLOCK..150 * BLOCK - 2]);
        assert!(
            worst < 0.03,
            "phase {phase}: a jump of {worst} at sample {} (index {} in its block)",
            at + BLOCK,
            (at + BLOCK) % BLOCK
        );
    }
}

// ---- what the file is given, through the recorder --------------------------------------------

#[derive(Default)]
struct Capture {
    pictures: Vec<(u64, u8)>, // (picture time, brightest channel)
    sound: Vec<f32>,          // left channel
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

/// Record `blocks` blocks of a quiet tone with a bright picture and a beep at block `flash`
/// (the same show time), drawing a picture every `every` blocks. Returns what the file got.
fn record(phase: u64, every: u64, blocks: u64, flash: u64) -> Capture {
    record_with(phase, every, blocks, flash, 0.05, 0.8)
}

/// As `record`, with the level of the 300 Hz tone and of the beep (0 for none).
fn record_with(phase: u64, every: u64, blocks: u64, flash: u64, tone: f32, beep: f32) -> Capture {
    assert_eq!(flash % every, 0, "the flash must land on a drawn picture");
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
    let mut e = engine();
    let clock = Clock::new();
    clock.install(&mut e);
    clock.set(phase);
    e.start_audio_recording(Some(audio.program), BTreeMap::new(), clock.base);
    let mut k = 0;
    while k < blocks {
        // `every` blocks per tick: the picture rate is 30 / every, the sound never skips.
        for _ in 0..every {
            clock.set(show_us(phase, k));
            let mut b = vec![0.0f32; BLOCK];
            for (i, v) in b.iter_mut().enumerate() {
                let n = k as usize * BLOCK + i;
                *v = tone * (n as f32 * 2.0 * std::f32::consts::PI * 300.0 / RATE as f32).sin();
                let into = n as i64 - (flash as usize * BLOCK) as i64;
                if (0..2400).contains(&into) {
                    *v += beep
                        * (into as f32 * 2.0 * std::f32::consts::PI * 1000.0 / RATE as f32).sin();
                }
            }
            e.process_follow(&[("mic1", &b)], BLOCK, 0);
            k += 1;
        }
        // The picture is made at the tick's own time, the start of its first block.
        let t = show_us(phase, k - every);
        let bright = k - every == flash;
        let px = if bright { 255 } else { 10 };
        iso.tick_audio(show_us(phase, k - 1)).unwrap();
        iso.program_frame(&Frame::solid(4, 4, [px, px, px, 255], t))
            .unwrap();
    }
    e.stop_audio_recording().unwrap();
    iso.tick_audio(show_us(phase, blocks)).unwrap();
    drop(iso);
    Arc::try_unwrap(cap)
        .ok()
        .expect("recorder dropped")
        .into_inner()
        .unwrap()
}

/// Milliseconds the beep's first sample comes after the flash picture's time.
fn offset_ms(c: &Capture) -> f64 {
    let pic = c
        .pictures
        .iter()
        .find(|p| p.1 > 200)
        .expect("a bright picture")
        .0;
    let onset = c
        .sound
        .iter()
        .position(|v| v.abs() > 0.3)
        .expect("a beep in the sound");
    onset as f64 * 1000.0 / RATE as f64 - pic as f64 / 1000.0
}

#[test]
fn a_picture_and_the_sound_made_together_are_together_in_the_file() {
    // The flash picture and the beep are made at the same show time (3.0 s). The file must put
    // them within 40 ms of each other, at a picture per block (30 fps) and at a picture every
    // third block (10 fps, as a slow tick leaves it), from any start time of the clock: dropped
    // pictures must not move the sound.
    for phase in [0u64, 21, 5_000_000, 1_234_567] {
        let fast = offset_ms(&record(phase, 1, 210, 90));
        let slow = offset_ms(&record(phase, 3, 210, 90));
        assert!(fast.abs() < 40.0, "30 fps, phase {phase}: {fast} ms");
        assert!(slow.abs() < 40.0, "10 fps, phase {phase}: {slow} ms");
        assert!(
            (fast - slow).abs() < 2.0,
            "phase {phase}: dropping pictures moved the sound ({fast} ms against {slow} ms)"
        );
    }
}

#[test]
fn the_recorded_sound_has_no_click_through_the_recorder_either() {
    // A loud tone (0.5 of full scale, so a hole of one zero sample is a jump of 0.1 or more
    // where steering a sample is 0.02) and the starts that decided the rounding of the blocks'
    // times: 0 included, which is the first to fail when the recorder puts a zero between blocks.
    for phase in (0..40u64).chain([5_000_000, 5_000_021, 1_234_567]) {
        let c = record_with(phase, 1, 210, 90, 0.5, 0.0);
        let lead = (phase * RATE / 1_000_000) as usize;
        let (worst, at) = worst_jump(&c.sound[lead + BLOCK * 2..]);
        assert!(
            worst < 0.03,
            "phase {phase}: a jump of {worst} at sample {} of the recorded sound",
            at + lead + BLOCK * 2
        );
    }
}

// ---- every file of a recording, stalled ticks, steering, and the encoded result ----------------

type Files = Arc<Mutex<BTreeMap<String, Vec<f32>>>>;

struct FilesSink(Files, String);
impl FrameSink for FilesSink {
    fn write(&mut self, _: &Frame) -> Result<(), RecordError> {
        Ok(())
    }
    fn write_audio(&mut self, b: &AudioBlock) -> Result<(), RecordError> {
        let mut m = self.0.lock().unwrap();
        m.entry(self.1.clone())
            .or_default()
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
struct FilesFactory(Files);
impl SinkFactory for FilesFactory {
    fn create(
        &mut self,
        path: &std::path::Path,
        _: u32,
        _: u32,
        _: Fps,
    ) -> Result<Box<dyn FrameSink>, RecordError> {
        let name = path.file_stem().unwrap().to_string_lossy().to_string();
        Ok(Box::new(FilesSink(self.0.clone(), name)))
    }
}

/// A mono clip's sound: the same tone on both sides of the mixer's pair.
struct Mono(f32, f32);
impl ClipAudioSource for Mono {
    fn read(&mut self, start: u64, out: &mut [f32]) -> usize {
        for i in 0..out.len() / 2 {
            let v = self.1
                * ((start + i as u64) as f32 * 2.0 * std::f32::consts::PI * self.0 / RATE as f32)
                    .sin();
            out[i * 2] = v;
            out[i * 2 + 1] = v;
        }
        out.len() / 2
    }
    fn duration_frames(&self) -> u64 {
        u64::MAX / 4
    }
}

/// The host's way of recording, with everything that was found to matter: the program's sound and
/// the sound of each source (a microphone and a clip) go through the recorder's own lanes to
/// files; ticks stall and then catch up several blocks at once, as the host does when a tick
/// runs long; the recorder's clock runs 0.1% fast against the samples, so steering repeats a
/// sample now and then (as it must, to stay with the picture); and the host's own device-timed
/// path (`process_at`) is used for a stretch in the middle.
fn record_files(phase: u64, seconds: u64) -> BTreeMap<String, Vec<f32>> {
    let files: Files = Arc::default();
    let dir = tempfile::tempdir().unwrap();
    let mut iso = IsoRecorder::start(
        dir.path(),
        0,
        Fps::F30,
        (4, 4),
        Box::new(FilesFactory(files.clone())),
        true,
    )
    .unwrap();
    iso.open_program((4, 4)).unwrap();
    let sources = vec!["mic1".to_string(), "clip".to_string()];
    let audio = iso.audio_sinks(&sources);
    iso.begin(0);
    let mut e = Engine::new(
        RATE as u32,
        vec![
            Channel::new("mic1", "Host", "program"),
            Channel::new("clipch", "Clip", "program"),
        ],
        vec![Bus::new("program", "Program")],
        "program",
    );
    e.mixer().bus_mut("program").unwrap().soft_clip_knee = None;
    e.add_clip("clip", "Clip", Box::new(Mono(250.0, 0.5)))
        .unwrap();
    let clock = Clock::new();
    clock.install(&mut e);
    clock.set(phase);
    e.start_audio_recording(Some(audio.program), audio.sources, clock.base);
    e.clip_play("clip");
    let total = seconds * RATE / BLOCK as u64;
    let mic = |k: u64| -> Vec<f32> {
        (0..BLOCK)
            .map(|i| {
                let n = k as usize * BLOCK + i;
                0.5 * (n as f32 * 2.0 * std::f32::consts::PI * 300.0 / RATE as f32).sin()
            })
            .collect()
    };
    let mut k = 0u64;
    let mut tick = 0u64;
    while k < total {
        // every fifth tick the loop is late and mixes three blocks in one go
        let run = if tick % 5 == 4 { 3 } else { 1 }.min(total - k);
        for _ in 0..run {
            clock.set(show_us(phase, k));
            let b = mic(k);
            if (total / 3..total / 2).contains(&k) {
                // the device-timed path: the block's time on the recording clock
                e.process_at(show_us(phase, k) - phase, &[("mic1", &b)], BLOCK);
            } else {
                e.process_follow(&[("mic1", &b)], BLOCK, 0);
            }
            k += 1;
        }
        // the recorder's clock, 0.1% fast
        let now = show_us(phase, k - 1) * 1001 / 1000;
        iso.source_frame("mic1", &Frame::solid(4, 4, [9, 9, 9, 255], now))
            .unwrap();
        iso.source_frame("clip", &Frame::solid(4, 4, [9, 9, 9, 255], now))
            .unwrap();
        iso.tick_audio(now).unwrap();
        iso.program_frame(&Frame::solid(4, 4, [9, 9, 9, 255], now))
            .unwrap();
        tick += 1;
    }
    e.stop_audio_recording().unwrap();
    iso.tick_audio(show_us(phase, total) * 1001 / 1000).unwrap();
    drop(iso);
    let m = files.lock().unwrap().clone();
    m
}

#[test]
fn no_file_of_a_recording_clicks_through_stalled_ticks_and_steering() {
    for phase in [0u64, 21, 777_777, 5_000_000] {
        let files = record_files(phase, 14);
        assert!(
            files.len() >= 3,
            "a program file and one per source, got {:?}",
            files.keys().collect::<Vec<_>>()
        );
        for (name, x) in &files {
            let from = (RATE as usize) / 5 + 2 * BLOCK; // past the lead-in silence and the first blocks
            let lead = (phase * RATE / 1_000_000) as usize;
            let from = from.max(lead + 2 * BLOCK);
            assert!(x.len() > 10 * RATE as usize, "{name}: {} samples", x.len());
            let (worst, at) = worst_jump(&x[from..]);
            assert!(
                worst < 0.04,
                "phase {phase}, {name}: a jump of {worst} at sample {} ({:.2} s)",
                at + from,
                (at + from) as f64 / RATE as f64
            );
        }
    }
}

// ---- the sound as it is decoded from an encoded file -------------------------------------------

fn have_ffmpeg() -> bool {
    std::process::Command::new("ffmpeg")
        .arg("-version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Encode `x` (mono 48 kHz) as AAC in an m4a and decode it back: what the owner's analysis reads.
fn through_aac(x: &[f32]) -> Vec<f32> {
    let dir = tempfile::tempdir().unwrap();
    let raw = dir.path().join("in.f32");
    let bytes: Vec<u8> = x.iter().flat_map(|v| v.to_le_bytes()).collect();
    std::fs::write(&raw, bytes).unwrap();
    let m4a = dir.path().join("out.m4a");
    let run = |args: &[&str]| {
        let o = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-y"])
            .args(args)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        o.stdout
    };
    run(&[
        "-f",
        "f32le",
        "-ar",
        "48000",
        "-ac",
        "1",
        "-i",
        raw.to_str().unwrap(),
        "-c:a",
        "aac",
        "-b:a",
        "256k",
        m4a.to_str().unwrap(),
    ]);
    let out = run(&[
        "-i",
        m4a.to_str().unwrap(),
        "-f",
        "f32le",
        "-ac",
        "1",
        "-ar",
        "48000",
        "-",
    ]);
    out.as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect()
}

#[test]
fn the_decoded_aac_of_a_recording_has_no_click_and_the_check_finds_one_if_there_is() {
    if !have_ffmpeg() {
        assert!(
            std::env::var_os("STUDIO_REQUIRE_FFPROBE").is_none(),
            "ffmpeg is required here"
        );
        eprintln!("ffmpeg not installed; skipping");
        return;
    }
    let files = record_files(0, 12);
    let program = files
        .iter()
        .find(|(k, _)| k.as_str() == "iso-mic1")
        .map(|(_, v)| v.clone())
        .expect("the microphone's own file");
    let decoded = through_aac(&program);
    // The encoder's delay and the lossy coding: the tone's straight-line miss stays far under a hole's.
    let from = 2 * RATE as usize;
    let (worst, at) = worst_jump(&decoded[from..decoded.len() - BLOCK]);
    eprintln!("decoded AAC, clean: worst jump {worst}");
    assert!(
        worst < 0.03,
        "a jump of {worst} at {:.3} s in the decoded AAC",
        (at + from) as f64 / RATE as f64
    );
    // The check itself: a zero in the same recorded sound every 4800 samples (the owner's
    // grid) must show in the decoded AAC.
    let mut holed = program.clone();
    for i in (RATE as usize / 2..holed.len()).step_by(4800) {
        holed[i] = 0.0;
    }
    let decoded = through_aac(&holed);
    let (worst, _) = worst_jump(&decoded[from..decoded.len() - BLOCK]);
    assert!(
        worst > 0.15,
        "the check does not see a zero sample on the grid in decoded AAC: {worst}"
    );
}
