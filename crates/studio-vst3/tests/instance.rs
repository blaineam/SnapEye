mod common;
use common::*;
use std::sync::Arc;

use studio_vst3::scan::parse_class_id;
use studio_vst3::{Instance, Module};

fn load(id: &str) -> Instance {
    let m = Arc::new(Module::load(&plugin_binary()).unwrap());
    Instance::new(m, &parse_class_id(id).unwrap(), 48_000, 256).unwrap()
}

#[test]
fn the_module_lists_its_audio_classes() {
    let m = Module::load(&plugin_binary()).unwrap();
    let mut names: Vec<String> = m.classes().into_iter().map(|c| c.name).collect();
    names.sort();
    assert_eq!(
        names,
        [
            "Studio Test Crasher",
            "Studio Test Gain",
            "Studio Test Hanger",
            "Studio Test Tone"
        ]
    );
    assert_eq!(m.classes()[0].vendor, "SnapEye tests");
    assert!(m.classes().iter().any(|c| c.id == gain()));
}

#[test]
fn a_missing_file_is_a_clear_error() {
    let e = Module::load(std::path::Path::new("/no/such/plugin.vst3"))
        .err()
        .unwrap();
    assert!(e.to_string().contains("could not load"), "{e}");
}

#[test]
fn the_plugin_processes_audio() {
    let mut p = load(&gain());
    p.load_state(&state(0.5, 0)).unwrap();
    let mut b = vec![1.0f32; 1000]; // longer than the block size: processed in pieces
    p.process(&mut b).unwrap();
    assert!(b.iter().all(|x| *x == 0.5));
}

#[test]
fn state_saves_and_restores_into_a_new_instance() {
    let a = load(&gain());
    a.load_state(&state(0.25, 7)).unwrap();
    let saved = a.save_state().unwrap();
    assert_eq!(saved, state(0.25, 7));
    let mut b = load(&gain());
    assert_eq!(b.latency_samples(), 0);
    b.load_state(&saved).unwrap();
    assert_eq!(b.latency_samples(), 7);
    let mut x = vec![1.0f32; 64];
    b.process(&mut x).unwrap();
    assert_eq!(x[..7], [0.0; 7], "latency is audible");
    assert_eq!(x[7], 0.25);
}

#[test]
fn the_tone_plugin_makes_sound_from_silence() {
    let mut p = load(&tone());
    let mut b = vec![0.0f32; 480];
    p.process(&mut b).unwrap();
    let peak = b.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!((peak - 0.5).abs() < 0.01, "{peak}");
}

#[test]
fn bad_state_is_rejected_not_fatal() {
    let p = load(&gain());
    assert!(p.load_state(&[1, 2, 3]).is_err());
}

#[test]
fn parameters_are_listed_moved_and_applied_to_the_next_block() {
    let mut p = load(&gain());
    let params = p.parameters();
    assert_eq!(
        params.len(),
        1,
        "the read-only editor flag is not automatable"
    );
    assert_eq!(params[0].name, "Gain");
    assert_eq!(params[0].default, 0.5);
    p.load_state(&state(1.0, 0)).unwrap();
    assert_eq!(p.param(0), Some(0.5));
    p.set_param(0, 0.25); // gain 0.5
    let mut b = vec![1.0f32; 64];
    p.process(&mut b).unwrap();
    assert!(b.iter().all(|x| *x == 0.5), "{:?}", &b[..4]);
    assert_eq!(p.param(0), Some(0.25));
    // a plugin without parameters lists none
    assert!(load(&tone()).parameters().is_empty());
}

#[test]
fn the_editor_attaches_to_a_window_reports_its_size_and_detaches() {
    let mut p = load(&gain());
    assert_eq!(p.param(1), Some(0.0));
    assert_eq!(p.open_editor(0x1234).unwrap(), (320, 200));
    assert_eq!(p.param(1), Some(1.0), "the plugin knows its editor is open");
    p.close_editor();
    assert_eq!(p.param(1), Some(0.0));
    assert!(
        load(&tone()).open_editor(0x1234).is_err(),
        "no editor, said plainly"
    );
    assert!(p.open_editor(0).is_err(), "no window, no editor");
}

#[test]
fn an_editor_that_asks_for_a_new_size_gets_it_through_the_frame() {
    let mut p = load(&gain());
    assert_eq!(p.open_editor(0x1234).unwrap(), (320, 200));
    assert_eq!(p.take_resize_request(), None);
    p.set_param(3, 1.0); // the test editor asks its frame for 480 x 300
    assert_eq!(p.take_resize_request(), Some((480, 300)));
    assert_eq!(p.take_resize_request(), None, "taken once");
    p.editor_resized(480, 300);
    assert_eq!(p.param(4), Some(480.0), "the editor was told its new width");
    p.close_editor();
    assert_eq!(p.take_resize_request(), None);
}
