mod common;
use common::*;
use std::path::PathBuf;
use std::time::Duration;

use studio_audio::mixer::{Bus, Channel};
use studio_audio::plugin::{
    encode_state, Chain, ChainSpec, PluginError, PluginHost, PluginInstance, SlotSpec,
};
use studio_audio_rt::engine::Engine;
use studio_vst3::{RemoteHost, RemotePlugin};

fn worker() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_studio-vst3-worker"))
}

/// A folder holding a copy of the test plugin where a scan would look.
fn plugin_folder(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("studio-vst3-folder-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::copy(plugin_binary(), d.join("StudioTest.vst3")).unwrap();
    d
}

fn host(tag: &str) -> RemoteHost {
    RemoteHost::new(worker()).with_folders(vec![plugin_folder(tag)])
}

fn slot(id: &str, a: f32, b: u32, bypass: bool) -> SlotSpec {
    SlotSpec {
        plugin: id.into(),
        bypass,
        state: Some(encode_state(&state(a, b))),
    }
}

#[test]
fn scanning_finds_the_plugins_in_a_separate_process() {
    let mut h = host("scan");
    assert!(h.sandboxed());
    let mut found: Vec<String> = h.scan().into_iter().map(|p| p.name).collect();
    found.sort();
    assert_eq!(
        found,
        [
            "Studio Test Crasher",
            "Studio Test Gain",
            "Studio Test Hanger",
            "Studio Test Tone"
        ]
    );
}

#[test]
fn a_missing_plugin_is_reported_by_the_chain() {
    let mut h = host("missing");
    h.scan();
    let spec = ChainSpec {
        slots: vec![slot("00000000000000000000000000000000", 1.0, 0, false)],
    };
    let chain = Chain::build(&spec, &mut h, 48_000);
    assert!(matches!(chain.problems()[0].error, PluginError::Missing(_)));
}

#[test]
fn a_chain_of_real_plugins_runs_in_order_with_state_and_latency() {
    let mut h = host("chain");
    h.scan();
    let spec = ChainSpec {
        slots: vec![
            slot(&gain(), 0.5, 4, false),
            slot(&gain(), 0.5, 6, false),
            slot(&gain(), 0.1, 0, true),
        ],
    };
    let mut c = Chain::build(&spec, &mut h, 48_000);
    assert!(c.problems().is_empty(), "{:?}", c.problems());
    assert_eq!(
        c.latency_samples(),
        10,
        "state restored: latencies add, bypassed slot excluded"
    );
    let mut b = vec![1.0f32; 64];
    c.process(&mut b);
    assert_eq!(b[..10], [0.0; 10]);
    assert_eq!(b[10], 0.25);
    // bypass takes the slot out, including its latency
    c.set_bypass(1, true);
    assert_eq!(c.latency_samples(), 4);
    let mut b = vec![1.0f32; 64];
    c.process(&mut b);
    assert_eq!(b[63], 0.5);
}

#[test]
fn state_saved_from_a_running_chain_restores_a_new_one() {
    let mut h = host("state");
    h.scan();
    let spec = ChainSpec {
        slots: vec![slot(&gain(), 0.25, 3, false)],
    };
    let mut c = Chain::build(&spec, &mut h, 48_000);
    let saved = c.save_spec();
    assert_eq!(saved.slots[0].state, spec.slots[0].state);
    let json = serde_json::to_string(&saved).unwrap();
    let again: ChainSpec = serde_json::from_str(&json).unwrap();
    let mut c2 = Chain::build(&again, &mut h, 48_000);
    assert_eq!(c2.latency_samples(), 3);
    let mut b = vec![1.0f32; 16];
    c2.process(&mut b);
    assert_eq!(b[3], 0.25);
}

#[test]
fn a_plugin_that_crashes_cannot_take_down_the_stream() {
    let mut h = host("crash");
    h.scan();
    let spec = ChainSpec {
        slots: vec![slot(&crash(), 0.0, 2, false), slot(&gain(), 0.5, 0, false)],
    };
    let mut c = Chain::build(&spec, &mut h, 48_000);
    assert!(c.problems().is_empty());
    let mut levels = vec![];
    for _ in 0..6 {
        let mut b = vec![1.0f32; 32];
        c.process(&mut b); // the crasher aborts its own process on the third block
        levels.push(b[31]);
    }
    assert_eq!(levels[..2], [0.5, 0.5], "before the crash");
    // the crash block and everything after: the crasher is out, the next plugin still works
    assert!(levels[3..].iter().all(|l| *l == 0.5), "{levels:?}");
    assert_eq!(c.problems().len(), 1, "reported once: {:?}", c.problems());
    assert_eq!(c.problems()[0].slot, 0);
    assert!(
        c.problems()[0].error.to_string().contains("crash"),
        "{:?}",
        c.problems()
    );
}

#[test]
fn a_crash_is_reported_as_a_crash_every_time_not_as_a_hang() {
    // Repeated, because the old report depended on how fast the system cleaned up the dead worker.
    for round in 0..5 {
        let mut h = host("crash-repeat");
        h.scan();
        let spec = ChainSpec {
            slots: vec![slot(&crash(), 0.0, 2, false)],
        };
        let mut c = Chain::build(&spec, &mut h, 48_000);
        for _ in 0..6 {
            c.process(&mut vec![1.0f32; 32]);
        }
        let p = c.problems();
        assert_eq!(p.len(), 1, "round {round}: {p:?}");
        let why = p[0].error.to_string();
        assert!(why.contains("crash"), "round {round}: {why}");
    }
}

#[test]
fn a_crash_inside_the_engine_leaves_the_mix_running() {
    let mut h = host("engine");
    h.scan();
    let mut e = Engine::new(
        48_000,
        vec![Channel::new("mic", "Mic", "pgm")],
        vec![Bus::new("pgm", "Program")],
        "pgm",
    );
    e.mixer().bus_mut("pgm").unwrap().soft_clip_knee = None;
    e.set_input_chain(
        "mic",
        &ChainSpec {
            slots: vec![slot(&crash(), 0.0, 1, false)],
        },
        &mut h,
    );
    let x = vec![0.5f32; 480];
    let mut last = 0.0;
    for _ in 0..20 {
        last = e.process(&[("mic", &x)], 480).program.l[479];
    }
    assert!(last > 0.3, "sound still reaches the program: {last}");
    assert_eq!(e.problems().len(), 1);
    assert_eq!(e.problems()[0].0, "mic");
}

#[test]
fn a_hung_plugin_is_given_up_on() {
    // A plug-in that really never returns, so the outcome does not depend on how fast the machine
    // is: whatever the deadline, the answer cannot arrive.
    let mut p = RemotePlugin::spawn(
        &worker(),
        &plugin_binary(),
        &hang(),
        48_000,
        Duration::from_secs(20),
    )
    .unwrap();
    p.set_deadline(Duration::from_millis(300));
    let mut b = vec![1.0f32; 32];
    assert!(p.process(&mut b).is_err());
    assert!(
        p.failure().unwrap().contains("responding"),
        "{:?}",
        p.failure()
    );
    assert_eq!(p.latency_samples(), 0);
    assert!(p.process(&mut b).is_err(), "stays failed");
}

#[test]
fn a_binary_that_is_not_a_plugin_fails_to_load_cleanly() {
    let junk = std::env::temp_dir().join(format!("junk-{}.vst3", std::process::id()));
    std::fs::write(&junk, b"not a library").unwrap();
    let e = RemotePlugin::spawn(&worker(), &junk, &gain(), 48_000, Duration::from_secs(10))
        .err()
        .unwrap();
    assert!(matches!(e, PluginError::LoadFailed(..)), "{e}");
    let _ = std::fs::remove_file(junk);
}

#[test]
fn long_blocks_are_split_and_the_audio_is_intact() {
    let mut p = RemotePlugin::spawn(
        &worker(),
        &plugin_binary(),
        &gain(),
        48_000,
        Duration::from_secs(10),
    )
    .unwrap();
    p.load_state(&state(2.0, 0)).unwrap();
    let mut b: Vec<f32> = (0..5000).map(|i| (i % 100) as f32 / 100.0).collect();
    let want: Vec<f32> = b.iter().map(|x| x * 2.0).collect();
    p.process(&mut b).unwrap();
    assert_eq!(b, want);
}

#[test]
fn automation_recorded_on_a_real_plugin_replays_on_the_exact_sample_in_a_worker() {
    let mut h = host("automation");
    h.scan();
    let spec = ChainSpec {
        slots: vec![slot(&gain(), 1.0, 0, false)],
    };
    let mut c = Chain::build(&spec, &mut h, 48_000);
    assert_eq!(c.parameters(0)[0].name, "Gain");
    // record: gain 0 from sample 100, gain 2 from sample 300
    c.start_automation_recording();
    let mut out = vec![];
    for n in 0..4 {
        let mut b = vec![1.0f32; 100];
        if n == 1 {
            c.set_param(0, 0, 0.0);
        }
        if n == 3 {
            c.set_param(0, 0, 1.0);
        }
        c.process(&mut b);
        out.extend(b);
    }
    let a = c.stop_automation_recording();
    assert_eq!(
        (out[99], out[100], out[299], out[300]),
        (1.0, 0.0, 0.0, 2.0)
    );
    // replay into a fresh chain (a new worker process) with different block sizes
    for sizes in [vec![400usize], vec![64, 36, 7, 293]] {
        let mut p = Chain::build(&spec, &mut h, 48_000);
        p.play_automation(a.clone());
        let mut got = vec![];
        for n in sizes {
            let mut b = vec![1.0f32; n];
            p.process(&mut b);
            got.extend(b);
        }
        assert_eq!(got, out);
    }
}

#[test]
fn the_editor_opens_through_the_worker_process() {
    let mut h = host("editor");
    h.scan();
    let spec = ChainSpec {
        slots: vec![slot(&gain(), 1.0, 0, false), slot(&tone(), 1.0, 0, false)],
    };
    let mut c = Chain::build(&spec, &mut h, 48_000);
    assert_eq!(c.open_editor(0, 0x4242).unwrap(), (320, 200));
    assert_eq!(c.param(0, 1), Some(1.0));
    c.close_editor(0);
    assert_eq!(c.param(0, 1), Some(0.0));
    assert!(c.open_editor(1, 0x4242).is_err());
}

#[test]
fn a_resize_request_crosses_the_worker_process_boundary() {
    let mut h = host("resize");
    h.scan();
    let spec = ChainSpec {
        slots: vec![slot(&gain(), 1.0, 0, false)],
    };
    let mut c = Chain::build(&spec, &mut h, 48_000);
    assert_eq!(c.open_editor(0, 0x4242).unwrap(), (320, 200));
    c.set_param(0, 3, 1.0);
    assert_eq!(c.editor_resize_request(0), Some((480, 300)));
    c.editor_resized(0, 480, 300);
    assert_eq!(c.param(0, 4), Some(480.0));
    c.close_editor(0);
}
