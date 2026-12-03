//! Hosting Apple's own Audio Units, which every Mac has, so no third-party plug-in is needed.
#![cfg(target_os = "macos")]

use studio_au::AuHost;
use studio_audio::plugin::{Automation, Chain, ChainSpec, PluginHost, SlotSpec};

fn find(h: &mut AuHost, name: &str) -> String {
    h.scan()
        .into_iter()
        .find(|p| p.name == name)
        .unwrap_or_else(|| panic!("{name} is not installed"))
        .id
}

fn param(params: &[studio_audio::plugin::ParamInfo], name: &str) -> u32 {
    params
        .iter()
        .find(|p| p.name.to_lowercase() == name)
        .unwrap_or_else(|| panic!("{name}: {params:?}"))
        .id
}

fn chain(h: &mut AuHost, id: &str, state: Option<String>) -> Chain {
    let spec = ChainSpec {
        slots: vec![SlotSpec {
            plugin: id.into(),
            bypass: false,
            state,
        }],
    };
    let c = Chain::build(&spec, h, 48_000);
    assert!(c.problems().is_empty(), "{:?}", c.problems());
    c
}

fn run(c: &mut Chain, x: &[f32], sizes: &[usize]) -> Vec<f32> {
    let (mut out, mut at) = (vec![], 0);
    for &n in sizes {
        let mut b = x[at..at + n].to_vec();
        c.process(&mut b);
        out.extend(b);
        at += n;
    }
    out
}

#[test]
fn the_built_in_effects_are_listed() {
    let mut h = AuHost::new();
    let names: Vec<String> = h.scan().into_iter().map(|p| p.name).collect();
    for n in ["AUDelay", "AUGraphicEQ", "AUDynamicsProcessor"] {
        assert!(names.iter().any(|x| x == n), "{n} missing from {names:?}");
    }
    assert!(h
        .scan()
        .iter()
        .all(|p| p.id.starts_with("au:") && p.id.len() == 17));
}

#[test]
fn a_delay_unit_delays_an_impulse_by_its_time_parameter() {
    let mut h = AuHost::new();
    let id = find(&mut h, "AUDelay");
    let mut c = chain(&mut h, &id, None);
    let params = c.parameters(0);
    let by = |n: &str| param(&params, n);
    let (time, mix, fb) = (by("delay time"), by("dry/wet mix"), by("feedback"));
    c.set_param(0, mix, 1.0); // all wet
    c.set_param(0, fb, 0.5); // 0 percent feedback (range is -100..100)
    c.set_param(0, time, 0.05); // 0.05 of 0..2 s: 0.1 s, 4800 samples
    let mut x = vec![0.0f32; 48_000];
    x[0] = 1.0;
    let y = run(&mut c, &x, &[4096; 11]);
    let peak = y
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        .map(|(i, v)| (i, *v))
        .unwrap();
    assert!(peak.1.abs() > 0.5, "an echo comes out: {peak:?}");
    assert!(
        peak.0.abs_diff(4800) < 200,
        "and it is 0.1 s late: {peak:?}"
    );
    // a different time parameter moves the echo
    let mut c2 = chain(&mut h, &id, None);
    c2.set_param(0, mix, 1.0);
    c2.set_param(0, fb, 0.5);
    c2.set_param(0, time, 0.10);
    let y2 = run(&mut c2, &x, &[4096; 11]);
    let p2 = y2
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        .unwrap()
        .0;
    assert!(p2 > peak.0 + 200, "{} then {p2}", peak.0);
}

#[test]
fn recorded_moves_replay_identically_whatever_the_block_size() {
    let mut h = AuHost::new();
    let id = find(&mut h, "AUDelay");
    let mut c = chain(&mut h, &id, None);
    let mix = param(&c.parameters(0), "dry/wet mix");
    let x: Vec<f32> = (0..9_600).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
    c.start_automation_recording();
    let mut rec = vec![];
    for n in 0..6 {
        if n == 2 {
            c.set_param(0, mix, 0.0); // dry from sample 3200
        }
        if n == 4 {
            c.set_param(0, mix, 1.0);
        }
        let mut b = x[n * 1600..(n + 1) * 1600].to_vec();
        c.process(&mut b);
        rec.extend(b);
    }
    let a: Automation = c.stop_automation_recording();
    assert_eq!(a.points.len(), 2);
    // while dry, the output is the input
    assert!(rec[3300..6300]
        .iter()
        .zip(&x[3300..6300])
        .all(|(a, b)| (a - b).abs() < 1e-4));
    for sizes in [vec![9_600usize], vec![1600; 6], vec![1000, 2200, 100, 6300]] {
        let mut p = chain(&mut h, &id, None);
        p.play_automation(a.clone());
        let got = run(&mut p, &x, &sizes);
        assert_eq!(got.len(), rec.len());
        let worst = got
            .iter()
            .zip(&rec)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(worst < 1e-4, "{sizes:?}: worst difference {worst}");
    }
}

#[test]
fn settings_save_and_restore_into_a_new_instance() {
    let mut h = AuHost::new();
    let id = find(&mut h, "AUDelay");
    let mut c = chain(&mut h, &id, None);
    let mix = param(&c.parameters(0), "dry/wet mix");
    c.set_param(0, mix, 0.0);
    let saved = c.save_spec();
    assert!(saved.slots[0].state.is_some());
    let mut again = chain(&mut h, &id, saved.slots[0].state.clone());
    let v = again.param(0, mix).unwrap();
    assert!(v < 0.01, "restored dry: {v}");
}

#[test]
fn an_equaliser_and_a_compressor_run_and_report_parameters() {
    let mut h = AuHost::new();
    for n in ["AUGraphicEQ", "AUDynamicsProcessor"] {
        let id = find(&mut h, n);
        let mut c = chain(&mut h, &id, None);
        assert!(!c.parameters(0).is_empty(), "{n} has parameters");
        let x: Vec<f32> = (0..8192).map(|i| (i as f32 * 0.1).sin() * 0.3).collect();
        let y = run(&mut c, &x, &[2048; 4]);
        assert!(y.iter().all(|v| v.is_finite()));
        assert!(y.iter().any(|v| v.abs() > 0.01), "{n} passes sound");
    }
}

#[test]
fn a_missing_unit_is_reported_not_fatal() {
    let mut h = AuHost::new();
    let spec = ChainSpec {
        slots: vec![SlotSpec {
            plugin: "au:aufx/zzzz/zzzz".into(),
            bypass: false,
            state: None,
        }],
    };
    let c = Chain::build(&spec, &mut h, 48_000);
    assert_eq!(c.problems().len(), 1);
}
