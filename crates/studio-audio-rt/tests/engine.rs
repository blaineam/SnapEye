use std::fs::File;

use studio_audio::mixer::{Bus, Channel};
use studio_audio::plugin::fake::FakeHost;
use studio_audio::plugin::{ChainSpec, SlotSpec};
use studio_audio_rt::backend::Tone;
use studio_audio_rt::engine::Engine;
use studio_audio_rt::recorder::Recorder;
use studio_audio_rt::wav;

const RATE: u32 = 8000;

fn spec(ids: &[(&str, bool)]) -> ChainSpec {
    ChainSpec {
        slots: ids
            .iter()
            .map(|(p, b)| SlotSpec {
                plugin: (*p).into(),
                bypass: *b,
                state: None,
            })
            .collect(),
    }
}

fn engine(channels: &[&str]) -> Engine {
    let mut e = Engine::new(
        RATE,
        channels.iter().map(|c| Channel::new(c, c, "pgm")).collect(),
        vec![Bus::new("pgm", "Program"), Bus::new("mon", "Monitor")],
        "pgm",
    );
    for c in channels {
        e.mixer()
            .channel_mut(c)
            .unwrap()
            .sends
            .push(studio_audio::mixer::BusSend {
                bus: "mon".into(),
                gain_db: 0.0,
            });
    }
    // Bus faders: unity, and no clipping so the arithmetic stays exact.
    for b in ["pgm", "mon"] {
        e.mixer().bus_mut(b).unwrap().soft_clip_knee = None;
    }
    e
}

/// Run `blocks` blocks of `n` frames of an impulse train and return the program's left channel.
fn run(e: &mut Engine, inputs: &[(&str, Vec<f32>)], n: usize) -> Vec<f32> {
    let total = inputs[0].1.len();
    let mut out = vec![];
    for start in (0..total).step_by(n) {
        let end = (start + n).min(total);
        let refs: Vec<(&str, &[f32])> = inputs.iter().map(|(i, b)| (*i, &b[start..end])).collect();
        out.extend(e.process(&refs, end - start).program.l);
    }
    out
}

fn impulse(at: usize, len: usize) -> Vec<f32> {
    let mut v = vec![0.0; len];
    v[at] = 1.0;
    v
}

#[test]
fn input_chains_run_in_order_and_master_chain_follows() {
    let mut e = engine(&["mic"]);
    e.set_input_chain(
        "mic",
        &spec(&[("gain:0.5:0", false), ("gain:0.5:0", false)]),
        &mut FakeHost,
    );
    e.set_bus_chain("pgm", &spec(&[("gain:0.5:0", false)]), &mut FakeHost);
    let out = run(&mut e, &[("mic", vec![1.0; 64])], 16);
    // pan law at centre is -3 dB per side; compare to a chain-free run
    let mut base = engine(&["mic"]);
    let b = run(&mut base, &[("mic", vec![1.0; 64])], 16);
    assert!(
        (out[63] / b[63] - 0.125).abs() < 1e-4,
        "{} vs {}",
        out[63],
        b[63]
    );
}

#[test]
fn bypass_removes_a_plugin_and_its_latency() {
    let mut e = engine(&["a", "b"]);
    e.set_input_chain("a", &spec(&[("gain:1:40", false)]), &mut FakeHost);
    assert_eq!(e.mix_latency_samples(), 40);
    e.set_input_bypass("a", 0, true);
    assert_eq!(e.mix_latency_samples(), 0);
}

#[test]
fn a_channel_without_plugins_is_delayed_to_match_one_with_plugins() {
    let mut e = engine(&["slow", "fast"]);
    e.set_input_chain("slow", &spec(&[("gain:1:25", false)]), &mut FakeHost);
    let out = run(
        &mut e,
        &[("slow", impulse(10, 200)), ("fast", impulse(10, 200))],
        32,
    );
    let hits: Vec<usize> = out
        .iter()
        .enumerate()
        .filter(|(_, v)| v.abs() > 1e-6)
        .map(|(i, _)| i)
        .collect();
    assert_eq!(
        hits,
        [35],
        "both impulses land together at 10 + 25: {hits:?}"
    );
}

#[test]
fn a_crashing_plugin_is_bypassed_reported_and_the_stream_continues() {
    let mut e = engine(&["mic"]);
    e.set_input_chain(
        "mic",
        &spec(&[("crash", false), ("gain:1:0", false)]),
        &mut FakeHost,
    );
    let out = run(&mut e, &[("mic", vec![1.0; 160])], 16);
    assert_eq!(out.len(), 160);
    assert!(
        out[150] > 0.5,
        "sound passes after the plugin is dropped: {}",
        out[150]
    );
    assert_eq!(e.problems().len(), 1);
    assert_eq!(e.problems()[0].0, "mic");
    assert!(out.iter().all(|v| v.is_finite()));
}

#[test]
fn the_program_delay_keeps_a_beep_on_its_flash() {
    // The flash-and-beep method: a "flash" (video) and a "beep" (audio) at the same instant.
    // Video is delayed by the same seconds as the program audio; they must still coincide.
    let mut e = engine(&["mic"]);
    let delay_s = 5.0;
    e.delay().set_seconds(delay_s);
    let flash_at = 1234usize;
    let total = (RATE as f64 * (delay_s + 1.0)) as usize + flash_at;
    let out = run(&mut e, &[("mic", impulse(flash_at, total))], 480);
    let beep = out.iter().position(|v| v.abs() > 1e-6).unwrap();
    let video_flash = flash_at + (delay_s * RATE as f64) as usize;
    assert_eq!(beep, video_flash, "audio is exactly as late as the video");
}

#[test]
fn the_monitor_bus_is_not_delayed() {
    let mut e = engine(&["mic"]);
    e.delay().set_seconds(2.0);
    let loud = vec![1.0f32; 16];
    let o = e.process(&[("mic", &loud)], 16);
    let o = e.process(&[("mic", &loud)], 16).live["mon"]
        .l
        .clone()
        .into_iter()
        .chain(o.program.l.clone())
        .collect::<Vec<_>>();
    assert!(
        o[..16].iter().any(|v| v.abs() > 0.1),
        "monitor is live at once"
    );
    assert!(
        o[16..].iter().all(|v| *v == 0.0),
        "program is still waiting out the delay"
    );
}

#[test]
fn multitrack_recording_with_monitoring_is_aligned_and_dry() {
    let dir = std::env::temp_dir().join(format!("studio-mt-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut e = engine(&["gtr", "vox"]);
    e.set_input_chain("vox", &spec(&[("gain:0.1:30", false)]), &mut FakeHost);
    let r = Recorder::start(&dir, &["gtr", "vox"], RATE, 0).unwrap();
    let p = r.paths().clone();
    e.start_recording(r);
    assert!(e.recording());
    let (mut g, mut v) = (Tone::new(RATE, 440.0, 0.5), Tone::new(RATE, 220.0, 0.25));
    let mut monitored = 0.0f32;
    for _ in 0..50 {
        let (gb, vb) = (g.next_block(64), v.next_block(64));
        let o = e.process(&[("gtr", &gb), ("vox", &vb)], 64);
        monitored = monitored.max(o.live["mon"].l.iter().fold(0.0, |m, x| m.max(x.abs())));
    }
    e.stop_recording().unwrap();
    assert!(monitored > 0.05, "the player hears themself");
    let (_, gs) = wav::read(File::open(&p["gtr"]).unwrap()).unwrap();
    let (_, vs) = wav::read(File::open(&p["vox"]).unwrap()).unwrap();
    assert_eq!((gs.len(), vs.len()), (3200, 3200));
    // dry: the plugin (gain 0.1 and 30 samples latency) is not baked into the recording
    let mut again = Tone::new(RATE, 220.0, 0.25);
    assert_eq!(vs[..64], again.next_block(64)[..]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_overdub_lines_up_with_the_backing_track() {
    // The performer plays a click on the beat they hear, but what they hear and what is
    // recorded are `round_trip` samples late. Skipping that many puts the take back on the beat.
    let dir = std::env::temp_dir().join(format!("studio-od-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let round_trip = 96usize;
    let backing_click = 500usize;
    let mut e = engine(&["take"]);
    let r = Recorder::start(&dir, &["take"], RATE, round_trip as u64).unwrap();
    let path = r.paths()["take"].clone();
    e.start_recording(r);
    // The take as the device delivers it: the click arrives round_trip late.
    let take = impulse(backing_click + round_trip, 1024);
    for c in take.chunks(128) {
        e.process(&[("take", c)], c.len());
    }
    e.stop_recording().unwrap();
    let (_, s) = wav::read(File::open(path).unwrap()).unwrap();
    assert_eq!(s.iter().position(|&x| x == 1.0), Some(backing_click));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn standby_silences_the_mics_brings_up_the_music_and_restores_exactly() {
    use studio_audio_rt::engine::StandbyPlan;
    let mut e = engine(&["mic", "music"]);
    e.mixer().channel_mut("music").unwrap().mute = true;
    e.mixer().channel_mut("mic").unwrap().gain_db = -6.0;
    let plan = StandbyPlan {
        duck: vec!["mic".into()],
        music_bed: Some("music".into()),
        music_gain_db: -12.0,
    };
    let level = |e: &mut Engine, mic: f32, music: f32| {
        let (m, u) = (vec![mic; 256], vec![music; 256]);
        let mut peak = 0.0f32;
        for _ in 0..4 {
            let o = e.process(&[("mic", &m), ("music", &u)], 256);
            peak = o.live["mon"].l.iter().fold(0.0, |a, x| a.max(x.abs()));
        }
        peak
    };
    assert!(level(&mut e, 0.5, 0.0) > 0.1, "the mic is heard live");
    e.enter_standby(&plan);
    assert!(e.in_standby());
    assert!(level(&mut e, 0.5, 0.0) < 1e-4, "mic silenced");
    assert!(level(&mut e, 0.0, 0.5) > 0.05, "music bed heard");
    e.enter_standby(&plan); // twice changes nothing
    e.leave_standby();
    assert!(!e.in_standby());
    assert!(
        level(&mut e, 0.0, 0.5) < 1e-4,
        "music muted again as before"
    );
    assert!(level(&mut e, 0.5, 0.0) > 0.1, "mic back");
    assert_eq!(e.mixer().channel_mut("mic").unwrap().gain_db, -6.0);
    e.leave_standby(); // no-op
}

#[test]
fn the_live_mixer_can_be_read_through_a_shared_reference() {
    let mut e = engine(&["mic"]);
    e.mixer().channel_mut("mic").unwrap().mute = true;
    let shared: &Engine = &e;
    assert!(shared.mixer_ref().channels().next().unwrap().mute);
}

#[test]
fn builtin_processors_share_a_chain_with_other_plugins() {
    use studio_audio::plugin::{PluginError, PluginInstance};
    use studio_audio_rt::hosts::{BuiltinHost, CompositeHost};
    struct Halve;
    impl PluginInstance for Halve {
        fn latency_samples(&self) -> u32 {
            4
        }
        fn process(&mut self, b: &mut [f32]) -> Result<(), PluginError> {
            b.iter_mut().for_each(|s| *s *= 0.5);
            Ok(())
        }
    }
    let mut builtin = BuiltinHost::default();
    builtin.register("builtin:halve", "Halve", |_| Box::new(Halve));
    let mut other = FakeHost;
    let mut host = CompositeHost {
        builtin: &mut builtin,
        other: &mut other,
    };
    let mut e = engine(&["mic"]);
    e.set_input_chain(
        "mic",
        &spec(&[
            ("builtin:halve", false),
            ("gain:0.5:0", false),
            ("builtin:nope", false),
        ]),
        &mut host,
    );
    assert_eq!(e.mix_latency_samples(), 4);
    assert_eq!(
        e.problems().len(),
        1,
        "an unknown built-in is reported, not fatal"
    );
    let out = run(&mut e, &[("mic", vec![1.0; 64])], 16);
    let mut base = engine(&["mic"]);
    let b = run(&mut base, &[("mic", vec![1.0; 64])], 16);
    assert!((out[63] / b[63] - 0.25).abs() < 1e-4);
}

#[test]
fn a_stereo_plugin_on_the_bus_runs_linked_and_mono_ones_run_per_side() {
    use studio_audio::plugin::{PluginError, StereoPluginInstance};
    use studio_audio_rt::hosts::{BuiltinHost, CompositeHost};
    /// Scales both sides by the louder side's gain reduction: a linked stereo effect.
    struct Linked;
    impl StereoPluginInstance for Linked {
        fn latency_samples(&self) -> u32 {
            3
        }
        fn process(&mut self, l: &mut [f32], r: &mut [f32]) -> Result<(), PluginError> {
            for (a, b) in l.iter_mut().zip(r.iter_mut()) {
                let g = if a.abs().max(b.abs()) > 0.5 { 0.5 } else { 1.0 };
                *a *= g;
                *b *= g;
            }
            Ok(())
        }
    }
    let mut builtin = BuiltinHost::default();
    builtin.register_stereo("builtin:linked", |_| Box::new(Linked));
    let mut other = FakeHost;
    let mut host = CompositeHost {
        builtin: &mut builtin,
        other: &mut other,
    };
    let mut e = engine(&["mic"]);
    e.set_bus_chain(
        "pgm",
        &spec(&[("builtin:linked", false), ("gain:0.5:0", false)]),
        &mut host,
    );
    assert!(e.problems().is_empty(), "{:?}", e.problems());
    assert_eq!(e.mix_latency_samples(), 3);
    e.set_bus_chain("pgm", &spec(&[("builtin:missing", false)]), &mut host);
    assert_eq!(e.problems().len(), 1);
}

fn tone(freq: f32, amp: f32, n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| amp * (std::f32::consts::TAU * freq * i as f32 / RATE as f32).sin())
        .collect()
}

#[test]
fn music_is_turned_down_while_a_microphone_carries_speech() {
    let mut e = engine(&["mic", "music"]);
    e.set_ducking("music", &["mic"], 1.0);
    let music = tone(300.0, 0.2, 800);
    // Warm up with music alone, then speak.
    let level = |e: &mut Engine, mic: &[f32]| {
        let mut peak = 0.0f32;
        for _ in 0..40 {
            let o = e.process(&[("mic", mic), ("music", &music)], 800);
            peak = o.live["mon"].l.iter().fold(0.0, |a, x| a.max(x.abs()));
        }
        peak
    };
    let quiet = vec![0.0f32; 800];
    let alone = level(&mut e, &quiet);
    let speech = tone(1000.0, 0.5, 800);
    let with_speech = level(&mut e, &speech);
    assert!(
        e.ducking_reduction_db() > 3.0,
        "{}",
        e.ducking_reduction_db()
    );
    assert!(with_speech > 0.0 && alone > 0.0);
    e.set_ducking_enabled(false);
    let off = level(&mut e, &speech);
    assert!(
        off > with_speech,
        "ducking off lets the music back up: {off} vs {with_speech}"
    );
}

#[test]
fn the_masker_keeps_the_dominant_voice_clear_of_a_quieter_one() {
    let mut e = engine(&["a", "b"]);
    e.set_masking(&["a", "b"], 1.0);
    let (loud, soft) = (tone(900.0, 0.5, 800), tone(1300.0, 0.25, 800));
    let mut last = vec![];
    for _ in 0..40 {
        last = e.process(&[("a", &loud), ("b", &soft)], 800).live["mon"]
            .l
            .clone();
    }
    let mut plain = engine(&["a", "b"]);
    let mut base = vec![];
    for _ in 0..40 {
        base = plain.process(&[("a", &loud), ("b", &soft)], 800).live["mon"]
            .l
            .clone();
    }
    let e_masked: f32 = last.iter().map(|x| x * x).sum();
    let e_plain: f32 = base.iter().map(|x| x * x).sum();
    assert!(
        e_masked < e_plain,
        "the quieter mic is turned down: {e_masked} vs {e_plain}"
    );
}

#[test]
fn an_input_tap_hears_the_processed_blocks_and_never_blocks_the_audio() {
    let mut e = engine(&["mic", "other"]);
    e.set_input_chain("mic", &spec(&[("gain:2:0", false)]), &mut FakeHost);
    let tap = e.tap_input("mic", 2);
    let x: Vec<f32> = (0..64).map(|i| i as f32 / 100.0).collect();
    e.process(&[("mic", &x[..]), ("other", &x[..])], 64);
    let b = tap.blocks.try_recv().unwrap();
    assert_eq!(b.len(), 64);
    assert!(
        (b[10] - 0.2).abs() < 1e-6,
        "the tap hears the block after the chain: {}",
        b[10]
    );
    assert!(tap.blocks.try_recv().is_err(), "only the tapped input");
    // a listener that never reads: the engine keeps going and counts what was lost
    for _ in 0..10 {
        e.process(&[("mic", &x[..])], 64);
    }
    assert_eq!(tap.dropped.load(std::sync::atomic::Ordering::Relaxed), 8);
}

#[test]
fn the_program_is_copied_to_a_sink_after_the_delay() {
    use std::sync::{Arc, Mutex};
    struct Grab(Arc<Mutex<(Vec<f32>, Vec<f32>)>>);
    impl studio_audio_rt::engine::ProgramSink for Grab {
        fn push(&mut self, l: &[f32], r: &[f32]) {
            let mut g = self.0.lock().unwrap();
            g.0.extend_from_slice(l);
            g.1.extend_from_slice(r);
        }
    }
    let got = Arc::new(Mutex::new((vec![], vec![])));
    let mut e = engine(&["mic"]);
    e.delay().set_seconds(0.25); // 2000 frames at 8 kHz
    e.set_program_sink(Box::new(Grab(got.clone())));
    let x = impulse(100, 4000);
    let mut out = vec![];
    for c in x.chunks(500) {
        out.extend(e.process(&[("mic", c)], c.len()).program.l);
    }
    let g = got.lock().unwrap();
    assert_eq!(g.0.len(), 4000, "every block reached the sink");
    assert_eq!(g.0, out, "the sink hears exactly the delayed program");
    let at = g.0.iter().position(|v| v.abs() > 1e-6).unwrap();
    assert_eq!(at, 2100, "the sink is delayed like the picture");
    drop(g);
    e.clear_program_sink();
    e.process(&[("mic", &x[..500])], 500);
    assert_eq!(got.lock().unwrap().0.len(), 4000, "cleared");
}

#[test]
fn the_engine_records_and_replays_a_parameter_move_on_an_input_chain() {
    // channel gain is unity and the pan law is a constant, so ratios between runs are exact
    let run_with = |e: &mut Engine| -> Vec<f32> {
        let x = vec![1.0f32; 1000];
        let mut out = vec![];
        for c in x.chunks(100) {
            out.extend(e.process(&[("mic", c)], c.len()).program.l);
        }
        out
    };
    let mut e = engine(&["mic"]);
    e.set_input_chain("mic", &spec(&[("gain:1:0", false)]), &mut FakeHost);
    assert_eq!(e.parameters("mic", 0)[0].name, "Gain");
    e.start_automation_recording("mic");
    let mut rec = vec![];
    for n in 0..10 {
        if n == 5 {
            e.set_param("mic", 0, 0, 0.0); // silence from sample 500
        }
        let b = vec![1.0f32; 100];
        rec.extend(e.process(&[("mic", &b)], 100).program.l);
    }
    let a = e.stop_automation_recording("mic");
    assert_eq!(a.points.len(), 1);
    assert!(rec[400..500].iter().any(|v| v.abs() > 0.1));
    assert!(rec[500..].iter().all(|v| v.abs() < 1e-6));
    let mut e2 = engine(&["mic"]);
    e2.set_input_chain("mic", &spec(&[("gain:1:0", false)]), &mut FakeHost);
    e2.play_automation("mic", a);
    let again = run_with(&mut e2);
    assert_eq!(again, rec, "the replay is the recording, sample for sample");
}

#[test]
fn an_input_can_be_added_and_removed_while_the_engine_runs() {
    let mut e = engine(&["a"]);
    assert!(e.add_channel(Channel::new("phone", "Phone", "pgm")).is_ok());
    assert!(e
        .add_channel(Channel::new("phone", "Again", "pgm"))
        .is_err());
    e.set_input_chain("phone", &spec(&[("gain:0.5:0", false)]), &mut FakeHost);
    let tap = e.tap_input("phone", 4);
    let x = vec![0.5f32; 4096];
    let mut heard = 0.0f32;
    for c in x.chunks(512) {
        let o = e.process(&[("a", &vec![0.0; c.len()][..]), ("phone", c)], c.len());
        heard = heard.max(o.program.l.iter().fold(0.0, |m, v| m.max(v.abs())));
    }
    assert!(heard > 0.1, "the new input is in the program: {heard}");
    assert!(tap.blocks.try_recv().is_ok());
    assert!(e.remove_channel("phone"));
    assert!(!e.remove_channel("phone"));
    // its sound is now ignored and its chain and tap are gone (the tap's channel closes)
    let o = e.process(&[("a", &vec![0.0; 512][..]), ("phone", &x[..512])], 512);
    assert!(o.program.l.iter().all(|v| v.abs() < 1e-6));
    while tap.blocks.try_recv().is_ok() {} // what was queued before the removal
    assert!(matches!(
        tap.blocks.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Disconnected)
    ));
    // the same id can come back (a phone that re-pairs)
    assert!(e.add_channel(Channel::new("phone", "Phone", "pgm")).is_ok());
}

#[test]
fn a_clip_can_have_a_plugin_chain_on_both_sides() {
    use studio_audio::clip::ClipAudioSource;
    struct Dc;
    impl ClipAudioSource for Dc {
        fn read(&mut self, _s: u64, out: &mut [f32]) -> usize {
            out.fill(0.8);
            out.len() / 2
        }
        fn duration_frames(&self) -> u64 {
            1 << 40
        }
    }
    let run = |e: &mut Engine| {
        let mut peak = 0.0f32;
        for _ in 0..80 {
            let x = vec![0.0f32; 256];
            let o = e.process(&[("a", &x)], 256);
            peak = o
                .program
                .l
                .iter()
                .chain(&o.program.r)
                .fold(0.0, |m, v| m.max(v.abs()));
        }
        peak
    };
    let mut e = engine(&["a"]);
    e.add_clip("movie", "Movie", Box::new(Dc)).unwrap();
    e.clip_play("movie");
    let plain = run(&mut e);
    e.set_clip_chain("movie", &spec(&[("gain:0.5:0", false)]), &mut FakeHost);
    let halved = run(&mut e);
    assert!((halved - plain * 0.5).abs() < 0.02, "{halved} vs {plain}");
    assert!(e.remove_clip("movie"));
    assert!(!e.remove_clip("movie"));
    assert!(e.clip_state("movie").is_none());
}
