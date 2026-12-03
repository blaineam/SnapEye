//! A video file's sound played on a cue, through the real engine: transport, volume, ducking,
//! recording and drift.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use studio_audio::clip::ClipAudioSource;
use studio_audio::mixer::{Bus, Channel};
use studio_audio::track::{AudioSink, MemoryAudio};
use studio_audio_rt::engine::Engine;

const RATE: u32 = 48_000;
const BLOCK: usize = 480;

/// A clip whose left sample at frame `f` is `f / 1e6` and right is `-f / 1e6`, so every sample of
/// the program says where in the clip it came from.
struct Ramp(u64);

impl ClipAudioSource for Ramp {
    fn read(&mut self, start: u64, out: &mut [f32]) -> usize {
        let n = (out.len() / 2).min(self.0.saturating_sub(start) as usize);
        for i in 0..n {
            let v = (start + i as u64) as f32 / 1e6;
            out[i * 2] = v;
            out[i * 2 + 1] = -v;
        }
        n
    }
    fn duration_frames(&self) -> u64 {
        self.0
    }
}

/// A steady tone clip.
struct Tone(f32, u64);

impl ClipAudioSource for Tone {
    fn read(&mut self, start: u64, out: &mut [f32]) -> usize {
        let n = (out.len() / 2).min(self.1.saturating_sub(start) as usize);
        for i in 0..n {
            let v = 0.5
                * ((start + i as u64) as f32 * 2.0 * std::f32::consts::PI * self.0 / RATE as f32)
                    .sin();
            out[i * 2] = v;
            out[i * 2 + 1] = v;
        }
        n
    }
    fn duration_frames(&self) -> u64 {
        self.1
    }
}

/// Constant level, for hearing clicks.
struct Dc(f32);

impl ClipAudioSource for Dc {
    fn read(&mut self, _s: u64, out: &mut [f32]) -> usize {
        out.fill(self.0);
        out.len() / 2
    }
    fn duration_frames(&self) -> u64 {
        u64::MAX / 4
    }
}

fn engine() -> Engine {
    let mut e = Engine::new(
        RATE,
        vec![Channel::new("mic1", "Host", "program")],
        vec![Bus::new("program", "Program")],
        "program",
    );
    e.mixer().bus_mut("program").unwrap().soft_clip_knee = None;
    e
}

fn run(e: &mut Engine, blocks: usize) -> Vec<f32> {
    let silence = vec![0.0f32; BLOCK];
    let mut left = vec![];
    for _ in 0..blocks {
        left.extend(e.process(&[("mic1", &silence)], BLOCK).program.l);
    }
    left
}

fn frame_of(l: f32) -> i64 {
    (l * 1e6).round() as i64
}

/// Settle the new inputs' faders, then report the gain a clip sample has in the program.
fn settled(e: &mut Engine) -> f32 {
    e.clip_play("clip");
    let l = run(e, 60);
    e.clip_stop("clip");
    run(e, 10);
    let at = 20_000;
    l[at] / (at as f32 / 1e6)
}

#[test]
fn play_pause_seek_and_loop_land_at_the_right_program_times() {
    let mut e = engine();
    e.add_clip("clip", "Clip", Box::new(Ramp(RATE as u64 * 60)))
        .unwrap();
    assert!(e.add_clip("clip", "Again", Box::new(Ramp(10))).is_err());
    let g = settled(&mut e);
    assert!(g > 0.5 && g < 1.5, "gain {g}");
    // play from the start at program sample 1 000 (block boundary: 960 + 40 of silence is not
    // needed: blocks are the unit)
    let before = run(&mut e, 4);
    assert!(before.iter().all(|v| v.abs() < 1e-6), "silent until played");
    e.clip_play("clip");
    let l = run(&mut e, 20); // 9 600 frames
    for k in [1_000usize, 5_000, 9_599] {
        let got = frame_of(l[k] / g);
        assert!(
            (got - k as i64).abs() <= 2,
            "program {k} carries clip frame {got}"
        );
    }
    // pause: silent after the fade, and the clock stops
    e.clip_pause("clip");
    let l = run(&mut e, 10);
    assert!(l[1_000..].iter().all(|v| v.abs() < 1e-6));
    let paused = e.clip_state("clip").unwrap().position_us;
    assert_eq!(
        paused,
        9_600 * 1_000_000 / RATE as u64,
        "paused where it was"
    );
    // resume continues from there
    e.clip_play("clip");
    let l = run(&mut e, 10);
    let got = frame_of(l[2_000] / g);
    assert!((got - (9_600 + 2_000)).abs() <= 2, "{got}");
    // seek while playing: lands at the new place
    e.clip_seek_us("clip", 30_000_000);
    let l = run(&mut e, 10);
    let got = frame_of(l[3_000] / g);
    assert!((got - (30 * RATE as i64 + 3_000)).abs() <= 2, "{got}");
    // loop 10 s to 10.1 s: plays inside it only, and keeps playing
    e.clip_set_loop_us("clip", Some((10_000_000, 10_100_000)));
    e.clip_seek_us("clip", 10_000_000);
    let l = run(&mut e, 60); // 28 800 frames: several laps of 4 800
    let lo = 10 * RATE as i64;
    for v in &l[1_000..] {
        let f = frame_of(*v / g);
        assert!(f >= lo - 2 && f <= lo + 4_800 + 2, "{f} outside the loop");
    }
    assert!(e.clip_state("clip").unwrap().playing);
}

#[test]
fn volume_mute_and_transport_changes_do_not_click() {
    let mut e = engine();
    e.add_clip("dc", "DC", Box::new(Dc(0.5))).unwrap();
    e.clip_play("dc");
    run(&mut e, 40);
    let step = |l: &[f32]| {
        (1..l.len())
            .map(|i| (l[i] - l[i - 1]).abs())
            .fold(0.0f32, f32::max)
    };
    e.clip_set_volume_db("dc", -20.0);
    let l = run(&mut e, 10);
    assert!(step(&l) < 0.01, "volume step of {}", step(&l));
    assert!(l[l.len() - 1] < l[0] * 0.2, "it did get quieter");
    e.clip_set_mute("dc", true);
    let l = run(&mut e, 10);
    assert!(step(&l) < 0.01, "mute step of {}", step(&l));
    assert!(l[l.len() - 1].abs() < 1e-4);
    let st = e.clip_state("dc").unwrap();
    assert!(st.muted && st.playing);
    e.clip_set_mute("dc", false);
    e.clip_set_volume_db("dc", 0.0);
    run(&mut e, 40);
    e.clip_pause("dc");
    let l = run(&mut e, 4);
    assert!(step(&l) < 0.05, "pause step of {}", step(&l));
}

#[test]
fn the_clips_sound_is_in_the_recorded_program_file() {
    let mut e = engine();
    e.add_clip("clip", "Clip", Box::new(Tone(1000.0, RATE as u64 * 10)))
        .unwrap();
    let base = Instant::now();
    let off = Arc::new(Mutex::new(Duration::ZERO));
    let o2 = off.clone();
    e.set_audio_clock(move || base + *o2.lock().unwrap());
    let program = MemoryAudio::default();
    let iso = MemoryAudio::default();
    let mut isos: BTreeMap<String, Box<dyn AudioSink>> = BTreeMap::new();
    isos.insert("clip".into(), Box::new(iso.clone()));
    e.start_audio_recording(Some(Box::new(program.clone())), isos, base);
    e.clip_play("clip");
    for _ in 0..100 {
        run(&mut e, 1);
        *off.lock().unwrap() += Duration::from_millis(10);
    }
    let frames = e.stop_audio_recording().unwrap();
    assert_eq!(frames["program"], 48_000);
    let p = program.samples();
    let left: Vec<f32> = p.chunks(2).map(|f| f[0]).skip(12_000).collect();
    let on = goertzel(&left, 1000.0);
    let off_tone = goertzel(&left, 1370.0);
    assert!(on > 0.2, "the 1 kHz tone is in the program recording: {on}");
    assert!(on > off_tone * 20.0, "and nothing else: {on} vs {off_tone}");
    let mono = iso.samples();
    assert_eq!(mono.len(), 48_000);
    assert!(
        goertzel(&mono[12_000..], 1000.0) > 0.2,
        "the clip's own file has it too"
    );
}

fn goertzel(x: &[f32], freq: f32) -> f32 {
    let w = 2.0 * std::f32::consts::PI * freq / RATE as f32;
    let (mut s1, mut s2) = (0.0f32, 0.0f32);
    let c = 2.0 * w.cos();
    for &v in x {
        let s = v + c * s1 - s2;
        s2 = s1;
        s1 = s;
    }
    2.0 * (s1 * s1 + s2 * s2 - c * s1 * s2).max(0.0).sqrt() / x.len().max(1) as f32
}

#[test]
fn a_microphone_is_turned_down_under_a_playing_clip_and_comes_back() {
    let mut e = engine();
    e.add_clip("clip", "Clip", Box::new(Tone(100.0, RATE as u64 * 60)))
        .unwrap();
    e.set_clip_ducking(&["mic1"], 12.0);
    let speech = vec![0.3f32; BLOCK];
    let mic_level = |e: &mut Engine, blocks: usize| {
        let mut peak = 0.0f32;
        for b in 0..blocks {
            let o = e.process(&[("mic1", &speech)], BLOCK);
            if b + 1 == blocks {
                // the mic is centred: compare the left side only where the clip is silent: use the
                // mixed program, the clip is a tone so measure the DC part by averaging
                let mean = o.program.l.iter().sum::<f32>() / BLOCK as f32;
                peak = mean.abs();
            }
        }
        peak
    };
    let open = mic_level(&mut e, 60);
    e.clip_play("clip");
    let ducked = mic_level(&mut e, 80);
    assert!(
        ducked < open * 0.35,
        "12 dB down is a quarter: {ducked} vs {open}"
    );
    e.clip_pause("clip");
    let back = mic_level(&mut e, 200);
    assert!(back > open * 0.9, "and it comes back: {back} vs {open}");
    e.set_clip_ducking_enabled(false);
    e.clip_play("clip");
    let off = mic_level(&mut e, 80);
    assert!(
        off > open * 0.9,
        "ducking can be turned off: {off} (open {open}, ducked {ducked}, back {back})"
    );
}

#[test]
fn a_ten_minute_clip_stays_in_step_with_the_recording_through_a_host_with_a_bursty_tick() {
    let mut e = engine();
    let clip_frames = RATE as u64 * 600;
    e.add_clip("clip", "Clip", Box::new(Ramp(clip_frames)))
        .unwrap();
    let base = Instant::now();
    let off = Arc::new(Mutex::new(Duration::ZERO));
    let o2 = off.clone();
    e.set_audio_clock(move || base + *o2.lock().unwrap());
    let program = MemoryAudio::default();
    e.start_audio_recording(Some(Box::new(program.clone())), BTreeMap::new(), base);
    // settle, then play
    let silence = vec![0.0f32; 1600];
    e.clip_play("clip");
    // the host: a 33 ms tick, up to 3 blocks of 1600 per tick, show clock decides
    let (mut audio_done, mut tick) = (0u64, 0u64);
    let total_ms = 540_000u64; // nine minutes
    while tick * 33 < total_ms {
        let target = (tick + 1) * 33 * 48;
        let mut ran = 0;
        while audio_done + 1600 <= target && ran < 3 {
            e.process(&[("mic1", &silence)], 1600);
            audio_done += 1600;
            ran += 1;
        }
        *off.lock().unwrap() = Duration::from_millis((tick + 1) * 33);
        tick += 1;
    }
    let st = e.clip_state("clip").unwrap();
    // the clip position is the number of samples played, exactly
    assert_eq!(st.position_us, audio_done * 1_000_000 / RATE as u64);
    let frames = e.stop_audio_recording().unwrap();
    let wall = tick * 33 * 48;
    assert!(
        (frames["program"] as i64 - wall as i64).abs() <= 1_920,
        "the recording is {} frames for {wall} of wall time",
        frames["program"]
    );
    // How far the clip's frame is from the recording time, early and late in the take. The host
    // mixes in blocks of 1600 frames (33 ms), so any single reading is within a block of the
    // recording time; what matters is that the offset does not grow.
    let p = program.samples();
    let offset_ms = |at_frame: usize| -> i64 {
        let clip_frame = frame_of(p[at_frame * 2]); // hard-panned left, unity gain
        (clip_frame - at_frame as i64) * 1000 / RATE as i64
    };
    let early = offset_ms(30 * RATE as usize);
    let late = offset_ms(p.len() / 2 - 20_000);
    assert!(
        early.abs() <= 40 && late.abs() <= 40,
        "{early} ms early, {late} ms late"
    );
    assert!(
        (late - early).abs() < 20,
        "the clip drifted {} ms against the recording over nine minutes",
        late - early
    );
}
