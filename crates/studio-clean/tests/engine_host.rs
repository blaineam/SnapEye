//! The clean-up hosted in the real-time engine: per input and on the master, next to other
//! plug-ins, with latency compensation, a live control handle and saved state.
#![allow(clippy::field_reassign_with_default, clippy::needless_range_loop)]
#![cfg(feature = "plugin")]
mod common;
use common::RATE;
use studio_audio::mixer::{Bus, Channel};
use studio_audio::plugin::fake::FakeHost;
use studio_audio::plugin::{encode_state, ChainSpec, SlotSpec};
use studio_audio_rt::engine::Engine;
use studio_audio_rt::hosts::{BuiltinHost, CompositeHost};
use studio_clean::plugin::CleanPlugin;
use studio_clean::*;
use studio_clean_metrics::*;

fn engine() -> Engine {
    let mut e = Engine::new(
        RATE as u32,
        vec![
            Channel::new("mic", "mic", "pgm"),
            Channel::new("cam", "cam", "pgm"),
        ],
        vec![Bus::new("pgm", "Program")],
        "pgm",
    );
    e.mixer().bus_mut("pgm").unwrap().soft_clip_knee = None;
    e
}

fn spec_with(settings: &Settings) -> ChainSpec {
    ChainSpec {
        slots: vec![SlotSpec {
            plugin: "builtin:clean:mic".into(),
            bypass: false,
            state: Some(encode_state(&serde_json::to_vec(settings).unwrap())),
        }],
    }
}

#[test]
fn clean_up_runs_per_input_in_the_engine_with_compensated_latency_and_a_live_control() {
    let controls = std::sync::Arc::new(std::sync::Mutex::new(Vec::<plugin::Control>::new()));
    let mut builtin = BuiltinHost::default();
    let c2 = controls.clone();
    builtin.register("builtin:clean:mic", "Clean-up", move |rate| {
        let (p, ctl) = CleanPlugin::new(rate, Role::Feed, Settings::default());
        c2.lock().unwrap().push(ctl);
        Box::new(p)
    });
    let mut other = FakeHost;
    let mut host = CompositeHost {
        builtin: &mut builtin,
        other: &mut other,
    };
    let mut e = engine();
    // saved settings in the chain spec are applied when the slot loads
    // noise reduction only: a levelling gain that moves would count as error in an SNR measure
    let mut s = Settings::default();
    s.noise = Feature::on(0.5);
    e.set_input_chain("mic", &spec_with(&s), &mut host);
    assert!(e.problems().is_empty(), "{:?}", e.problems());
    let lat = e.mix_latency_samples();
    assert!(
        lat > 400,
        "the clean-up's latency is reported to the mixer ({lat})"
    );

    let ctl = controls.lock().unwrap()[0].clone();
    assert_eq!(ctl.settings(), s, "the saved state reached the instance");

    // noisy speech through the engine: noise reduction is measurable at the program output
    let (clean, _) = speech_like(RATE, 20.0, 5);
    let noisy = mix_at_snr(&clean, &white_noise(clean.len(), -40.0, 1), 8.0);
    let mut out = vec![];
    for chunk in noisy.chunks(480) {
        out.extend(e.process(&[("mic", chunk)], chunk.len()).program.l);
    }
    let from = 6 * 48000;
    let before = snr_db(&clean[from..], &noisy[from..], 0);
    let after = snr_db(&clean[from..], &out[from..], lat as usize);
    println!("engine: SNR {before:.1} -> {after:.1} dB (mixer latency {lat})");
    assert!(after - before >= 4.0);

    // the live control: working meters move, bypass is honoured
    let st = ctl.status().expect("status published");
    println!("{st:?}");
    assert!(st.working("noise") > 0.2);
    let mut s2 = ctl.settings();
    s2.bypass = true;
    ctl.set_settings(s2);
    let mut tail = vec![];
    for chunk in noisy[..48000].chunks(480) {
        tail.extend(e.process(&[("mic", chunk)], chunk.len()).program.l);
    }
    // after the bypass fade the feed is the dry sound (the mixer scales it; compare by SNR)
    let dry = snr_db(
        &noisy[24000..48000 - lat as usize],
        &tail[24000..],
        lat as usize,
    );
    assert!(dry > 40.0, "bypass is not the dry sound: {dry} dB");
    ctl.learn();
    ctl.set_frozen(true);
}

#[test]
fn clean_up_sits_on_the_master_bus_and_holds_loudness() {
    let mut builtin = BuiltinHost::default();
    builtin.register("builtin:clean:mic", "Clean-up", |rate| {
        let (p, _c) = CleanPlugin::new(rate, Role::Master, Settings::preset(Preset::Master));
        Box::new(p)
    });
    let mut other = FakeHost;
    let mut host = CompositeHost {
        builtin: &mut builtin,
        other: &mut other,
    };
    let mut e = engine();
    let spec = ChainSpec {
        slots: vec![SlotSpec {
            plugin: "builtin:clean:mic".into(),
            bypass: false,
            state: None,
        }],
    };
    e.set_bus_chain("pgm", &spec, &mut host);
    assert!(e.problems().is_empty());
    let (mut x, _) = speech_like(RATE, 60.0, 9);
    let cur = lufs_integrated(&[&x], RATE);
    gain_db(&mut x, -33.0 - cur);
    let mut l = vec![];
    for chunk in x.chunks(480) {
        l.extend(e.process(&[("mic", chunk)], chunk.len()).program.l);
    }
    // the engine's mixer path is not unity (pan law, faders), so judge the *loudness the chain
    // delivers relative to its own input*: it must have lifted a -33 LUFS feed substantially
    let out = lufs_integrated(&[&l[10 * 48000..]], RATE);
    println!("master through the engine: {out:.1} LUFS from -33");
    assert!(out > -27.0, "{out}");
    assert!(true_peak_db(&l) < 0.0);
}

#[test]
fn stereo_master_slot_keeps_the_image_and_holds_loudness() {
    use studio_clean::plugin::StereoCleanPlugin;
    let mut builtin = BuiltinHost::default();
    builtin.register_stereo("builtin:clean:master", |rate| {
        let (p, _c) = StereoCleanPlugin::new(rate, Role::Master, Settings::preset(Preset::Master));
        Box::new(p)
    });
    let mut other = FakeHost;
    let mut host = CompositeHost {
        builtin: &mut builtin,
        other: &mut other,
    };
    let mut e = engine();
    let spec = ChainSpec {
        slots: vec![SlotSpec {
            plugin: "builtin:clean:master".into(),
            bypass: false,
            state: None,
        }],
    };
    e.set_bus_chain("pgm", &spec, &mut host);
    assert!(e.problems().is_empty(), "{:?}", e.problems());
    let (mut x, _) = speech_like(RATE, 60.0, 9);
    let cur = lufs_integrated(&[&x], RATE);
    gain_db(&mut x, -33.0 - cur);
    let (mut l, mut r) = (vec![], vec![]);
    for chunk in x.chunks(480) {
        let o = e.process(&[("mic", chunk)], chunk.len()).program;
        l.extend(o.l);
        r.extend(o.r);
    }
    let out = lufs_integrated(&[&l[10 * 48000..], &r[10 * 48000..]], RATE);
    println!("stereo master through the engine: {out:.1} LUFS from -33");
    assert!(out > -27.0, "{out}");
    // linked: the two sides keep their level relationship
    let d = rms_db(&l[10 * 48000..]) - rms_db(&r[10 * 48000..]);
    assert!(d.abs() < 0.5, "image moved {d} dB");
}
