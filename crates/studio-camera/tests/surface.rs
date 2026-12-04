//! The camera surface: state shape for the Cameras tab, presses, held-move watchdog, presets,
//! scene recall, and a software colour match driven through presses.

use std::time::Duration;

use serde_json::{json, Value};
use studio_camera::control::*;
use studio_camera::fake::FakeUvc;
use studio_camera::ndi_ptz::{FakeNdi, NdiCall, NdiPtzCamera};
use studio_camera::presets::{Shot, ShotTarget};
use studio_camera::surface::{CameraRig, Thumb};
use studio_camera::visca::sim::{shared, SimTransport};
use studio_camera::visca::{Timeouts, ViscaCamera};
use studio_color::synth::{CameraModel, Scene};
use studio_core::ui::dispatch;

fn visca() -> (Box<dyn CameraControl>, studio_camera::visca::sim::Shared) {
    let sim = shared();
    let mut c = ViscaCamera::new(SimTransport::new(sim.clone()));
    c.timeouts = Timeouts {
        ack: Duration::from_millis(30),
        completion: Duration::from_millis(60),
        retries: 0,
    };
    (Box::new(c), sim)
}

fn press(rig: &mut CameraRig, now: u64, id: &str, arg: Value) -> Value {
    dispatch(rig, now, &json!({"op": "press", "id": id, "arg": arg}))
}

fn cam<'a>(state: &'a Value, id: &str) -> &'a Value {
    state["state"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["kind"] == "camera" && i["id"] == id)
        .unwrap()
}

#[test]
fn state_lists_only_what_each_camera_reports() {
    let mut rig = CameraRig::new();
    rig.add("web", "Webcam", "uvc", Box::new(FakeUvc::webcam()));
    let (v, _) = visca();
    rig.add("ptz", "PTZ", "ip", v);
    rig.add(
        "ndi",
        "NDI cam",
        "ndi",
        Box::new(NdiPtzCamera::new(FakeNdi::new(), "studio")),
    );
    let s = dispatch(&mut rig, 0, &json!({"op": "state"}));
    assert_eq!(s["ok"], true);
    let web = cam(&s, "web");
    assert_eq!(web["type"], "uvc");
    for id in [
        "wb",
        "exposure",
        "focus",
        "brightness",
        "contrast",
        "saturation",
        "sharpness",
        "gain",
        "zoom",
    ] {
        assert!(web["controls"][id].is_object(), "{id}");
    }
    assert!(web["controls"]["iris"].is_null(), "a webcam has no iris");
    assert_eq!(web["controls"]["wb"]["auto"], true);
    assert_eq!(web["controls"]["brightness"]["auto"], Value::Null);
    assert_eq!(web["controls"]["wb"]["min"], 2800.0);
    assert_eq!(web["controls"]["wb"]["unit"], "K");
    assert!(
        web["ptz"]["pan"].is_number(),
        "zoom-only cameras still show the pad's zoom"
    );
    let ptz = cam(&s, "ptz");
    assert!(ptz["controls"]["iris"].is_object() && ptz["controls"]["wb_red"].is_object());
    assert!(ptz["controls"]["contrast"].is_null());
    assert_eq!(ptz["matchState"], "unmatched");
    let ndi = cam(&s, "ndi");
    assert_eq!(ndi["type"], "ndi");
    assert!(ndi["controls"]["focus"]["auto"].is_boolean());
    let last = s["state"]["items"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(
        last,
        json!({"kind": "match", "reference": null, "locked": false})
    );
    // A camera that does not answer is listed, offline, with nothing to control.
    let (v, sim) = visca();
    sim.lock().unwrap().faults.silent = true;
    rig.add("dead", "Dead", "ip", v);
    let s = dispatch(&mut rig, 0, &json!({"op": "state"}));
    assert_eq!(cam(&s, "dead")["online"], false);
    assert_eq!(cam(&s, "dead")["health"]["level"], "offline");
    assert_eq!(cam(&s, "dead")["controls"], json!({}));
}

#[test]
fn setting_controls_and_auto_through_presses() {
    let mut rig = CameraRig::new();
    rig.add("web", "Webcam", "uvc", Box::new(FakeUvc::webcam()));
    let r = press(
        &mut rig,
        0,
        "cam_set",
        json!({"id": "web", "control": "brightness", "value": 200}),
    );
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(cam(&r, "web")["controls"]["brightness"]["value"], 200.0);
    let r = press(
        &mut rig,
        0,
        "cam_set",
        json!({"id": "web", "control": "wb", "auto": false}),
    );
    assert_eq!(cam(&r, "web")["controls"]["wb"]["auto"], false);
    let r = press(
        &mut rig,
        0,
        "cam_set",
        json!({"id": "web", "control": "wb", "value": 5000}),
    );
    assert_eq!(cam(&r, "web")["controls"]["wb"]["value"], 5000.0);
    let r = press(
        &mut rig,
        0,
        "cam_set",
        json!({"id": "web", "control": "wb", "auto": true}),
    );
    assert_eq!(cam(&r, "web")["controls"]["wb"]["auto"], true);
    for (arg, needle) in [
        (
            json!({"id": "web", "control": "iris", "value": 1}),
            "no iris control",
        ),
        (
            json!({"id": "web", "control": "brightness", "value": 9999}),
            "must be between",
        ),
        (
            json!({"id": "web", "control": "brightness", "auto": true}),
            "no auto",
        ),
        (
            json!({"id": "web", "control": "nonsense", "value": 1}),
            "which control",
        ),
        (
            json!({"id": "nope", "control": "zoom", "value": 1}),
            "no camera",
        ),
        (json!({"id": "web", "control": "zoom"}), "value or auto"),
    ] {
        let r = press(&mut rig, 0, "cam_set", arg);
        assert_eq!(r["ok"], false);
        assert!(r["error"].as_str().unwrap().contains(needle), "{r}");
    }
    assert_eq!(press(&mut rig, 0, "bogus", json!({}))["ok"], false);
}

#[test]
fn a_held_move_stops_by_itself_if_the_release_is_lost() {
    let mut rig = CameraRig::new();
    let (v, sim) = visca();
    rig.add("ptz", "PTZ", "ip", v);
    let r = press(
        &mut rig,
        1_000_000,
        "cam_ptz",
        json!({"id": "ptz", "dir": "up-right"}),
    );
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(cam(&r, "ptz")["ptz"]["moving"], true);
    {
        let s = sim.lock().unwrap();
        assert!(s.vel.0 > 0.0 && s.vel.1 > 0.0, "{:?}", s.vel);
        assert!(
            s.vel.0.abs() <= 0.6 && s.vel.1.abs() <= 0.6,
            "held moves are gentle: {:?}",
            s.vel
        );
    }
    rig.poll(2_000_000);
    assert!(sim.lock().unwrap().vel.0 > 0.0, "still held after 1 s");
    rig.poll(1_000_000 + rig.ptz_timeout_us + 1);
    assert_eq!(
        sim.lock().unwrap().vel,
        (0.0, 0.0, 0.0),
        "the watchdog stopped it"
    );
    assert_eq!(
        cam(&dispatch(&mut rig, 0, &json!({"op": "state"})), "ptz")["ptz"]["moving"],
        false
    );
    // Normal release.
    press(
        &mut rig,
        10_000_000,
        "cam_ptz",
        json!({"id": "ptz", "dir": "left"}),
    );
    assert!(sim.lock().unwrap().vel.0 < 0.0);
    let r = press(&mut rig, 10_100_000, "cam_ptz_stop", json!({"id": "ptz"}));
    assert_eq!(r["ok"], true);
    assert_eq!(sim.lock().unwrap().vel, (0.0, 0.0, 0.0));
    assert_eq!(
        press(
            &mut rig,
            0,
            "cam_ptz",
            json!({"id": "ptz", "dir": "sideways"})
        )["ok"],
        false
    );
    // Home goes to the centre.
    sim.lock().unwrap().pan = 800;
    press(&mut rig, 0, "cam_ptz", json!({"id": "ptz", "dir": "home"}));
    assert_eq!(sim.lock().unwrap().pan, 0);
    // A camera with no pan/tilt refuses.
    let mut r2 = CameraRig::new();
    r2.add("web", "Webcam", "uvc", Box::new(FakeUvc::empty("x")));
    assert_eq!(
        press(&mut r2, 0, "cam_ptz", json!({"id": "web", "dir": "up"}))["ok"],
        false
    );
}

#[test]
fn presets_save_recall_delete_on_hardware_and_by_pose() {
    let mut rig = CameraRig::new();
    let (v, sim) = visca();
    rig.add("ptz", "PTZ", "ip", v);
    rig.add("web", "Webcam", "uvc", Box::new(FakeUvc::webcam()));
    // Hardware presets on the VISCA camera.
    sim.lock().unwrap().pan = 500;
    let r = press(
        &mut rig,
        0,
        "cam_preset",
        json!({"id": "ptz", "action": "save", "name": "Podium"}),
    );
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(
        cam(&r, "ptz")["presets"],
        json!([{"id": "0", "name": "Podium"}])
    );
    assert!(sim.lock().unwrap().presets.contains_key(&0));
    sim.lock().unwrap().pan = 0;
    press(
        &mut rig,
        0,
        "cam_preset",
        json!({"id": "ptz", "action": "recall", "preset": "0"}),
    );
    assert_eq!(sim.lock().unwrap().pan, 500);
    // A webcam keeps the pose itself.
    press(
        &mut rig,
        0,
        "cam_set",
        json!({"id": "web", "control": "zoom", "value": 300}),
    );
    press(&mut rig, 0, "cam_ptz", json!({"id": "web", "dir": "home"}));
    let r = press(
        &mut rig,
        0,
        "cam_preset",
        json!({"id": "web", "action": "save"}),
    );
    assert_eq!(cam(&r, "web")["presets"][0]["name"], "Preset 1");
    press(
        &mut rig,
        0,
        "cam_set",
        json!({"id": "web", "control": "zoom", "value": 100}),
    );
    let r = press(
        &mut rig,
        0,
        "cam_preset",
        json!({"id": "web", "action": "recall", "preset": 0}),
    );
    assert_eq!(r["ok"], true, "{r}");
    let r = press(
        &mut rig,
        0,
        "cam_preset",
        json!({"id": "ptz", "action": "delete", "preset": "0"}),
    );
    assert_eq!(cam(&r, "ptz")["presets"], json!([]));
    assert_eq!(
        press(
            &mut rig,
            0,
            "cam_preset",
            json!({"id": "ptz", "action": "recall", "preset": "0"})
        )["ok"],
        false
    );
    assert_eq!(
        press(
            &mut rig,
            0,
            "cam_preset",
            json!({"id": "ptz", "action": "explode"})
        )["ok"],
        false
    );
}

#[test]
fn a_scene_brings_its_camera_shots_and_reports_cameras_that_fail() {
    let mut rig = CameraRig::new();
    let (v, sim) = visca();
    rig.add("ptz", "PTZ", "ip", v);
    rig.add("web", "Webcam", "uvc", Box::new(FakeUvc::webcam()));
    sim.lock().unwrap().pan = 700;
    sim.lock().unwrap().zoom = 0x2000;
    press(
        &mut rig,
        0,
        "cam_preset",
        json!({"id": "ptz", "action": "save", "name": "Wide"}),
    );
    rig.shots.set(
        "wide",
        Shot {
            camera: "ptz".into(),
            target: ShotTarget::Preset { slot: 0 },
            move_s: 0.0,
        },
    );
    rig.shots.set(
        "wide",
        Shot {
            camera: "web".into(),
            target: ShotTarget::Pose {
                pose: Pose {
                    zoom: 1.0,
                    ..Pose::default()
                },
            },
            move_s: 0.0,
        },
    );
    rig.shots.set(
        "wide",
        Shot {
            camera: "gone".into(),
            target: ShotTarget::Preset { slot: 1 },
            move_s: 0.0,
        },
    );
    sim.lock().unwrap().pan = 0;
    sim.lock().unwrap().zoom = 0;
    let failed = rig.recall_scene("wide");
    assert_eq!(sim.lock().unwrap().pan, 700);
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].0, "gone");
    assert!(failed[0].1.contains("not connected"));
    assert!(rig.recall_scene("no such scene").is_empty());
    // Round trips through JSON for the project file.
    let j = serde_json::to_string(&rig.shots).unwrap();
    assert_eq!(
        serde_json::from_str::<studio_camera::presets::ShotList>(&j).unwrap(),
        rig.shots
    );
    // A shot with a smooth move comes back as a planned move, not an instant jump.
    let mut list = rig.shots.clone();
    list.set(
        "slow",
        Shot {
            camera: "web".into(),
            target: ShotTarget::Pose {
                pose: Pose {
                    zoom: 1.0,
                    ..Pose::default()
                },
            },
            move_s: 6.0,
        },
    );
    let mut web = FakeUvc::webcam();
    let (rep, moves) =
        list.recall_scene("slow", &mut [("web", &mut web as &mut dyn CameraControl)]);
    assert!(rep.failed.is_empty());
    assert_eq!(moves.len(), 1);
    assert!(
        moves[0].1.duration_s >= 6.0 - 1e-3,
        "{}",
        moves[0].1.duration_s
    );
    assert_eq!(web.pose.zoom, 0.0, "not moved yet: the runner moves it");
    list.remove("slow", "web");
    assert!(list.shots_for("slow").is_empty());
}

fn thumb(scene: &Scene, cam: &CameraModel) -> Thumb {
    Thumb {
        width: scene.width,
        height: scene.height,
        rgba: scene.shoot(cam),
    }
}

#[test]
fn match_to_reference_through_presses_with_lock_and_clear() {
    let scene = Scene::studio(96, 54);
    let mut rig = CameraRig::new();
    rig.add("ref", "Reference", "uvc", Box::new(FakeUvc::empty("ref")));
    rig.add("b", "Camera B", "uvc", Box::new(FakeUvc::empty("b")));
    let err = CameraModel {
        wb: [1.2, 1.0, 0.85],
        stops: 0.4,
        ..CameraModel::PERFECT
    };
    rig.feed("ref", thumb(&scene, &CameraModel::PERFECT));
    rig.feed("b", thumb(&scene, &err));
    assert_eq!(
        press(&mut rig, 0, "match_run", json!({}))["ok"],
        false,
        "needs a reference first"
    );
    let r = press(&mut rig, 0, "match_reference", json!({"id": "ref"}));
    assert_eq!(cam(&r, "ref")["matchState"], "reference");
    assert_eq!(cam(&r, "b")["matchState"], "unmatched");
    assert_eq!(press(&mut rig, 0, "match_run", json!({}))["ok"], true);
    let mut t = 0u64;
    for _ in 0..400 {
        t += 250_000;
        rig.poll(t);
    }
    let s = dispatch(&mut rig, t, &json!({"op": "state"}));
    let b = cam(&s, "b");
    assert_eq!(b["matchState"], "matched", "{b}");
    assert!(b["delta"].as_f64().unwrap() < 2.0, "{b}");
    assert!(!rig.grade("b").is_identity());
    assert!(rig.grade("ref").is_identity());
    // Lock holds the grade even when the picture drifts.
    press(&mut rig, t, "match_lock", json!({"on": true}));
    let locked = rig.grade("b");
    rig.feed("b", thumb(&scene, &CameraModel { stops: 0.9, ..err }));
    for _ in 0..80 {
        t += 250_000;
        rig.poll(t);
    }
    assert_eq!(rig.grade("b"), locked);
    let s = dispatch(&mut rig, t, &json!({"op": "state"}));
    assert_eq!(
        s["state"]["items"].as_array().unwrap().last().unwrap()["locked"],
        true
    );
    assert_eq!(
        cam(&s, "b")["matchState"],
        "drifted",
        "the UI is told it has drifted"
    );
    // On air also holds, and clearing drops the correction.
    press(&mut rig, t, "match_lock", json!({"on": false}));
    rig.set_on_air("b", true);
    let g = rig.grade("b");
    for _ in 0..40 {
        t += 250_000;
        rig.poll(t);
    }
    assert_eq!(rig.grade("b"), g);
    press(&mut rig, t, "match_clear", json!({}));
    assert!(rig.grade("b").is_identity());
    // Choosing another reference starts over.
    press(&mut rig, t, "match_reference", json!({"id": "b"}));
    assert_eq!(
        cam(&dispatch(&mut rig, t, &json!({"op": "state"})), "b")["matchState"],
        "reference"
    );
}

#[test]
fn ndi_commands_map_to_the_ndi_calls() {
    let fake = FakeNdi::new();
    let calls = fake.calls.clone();
    let mut c = NdiPtzCamera::new(fake, "studio");
    let caps = c.capabilities().unwrap();
    assert!(caps.ptz.pan_tilt && caps.ptz.presets == 100 && caps.has_auto(Control::Focus));
    c.ptz_goto(Pose {
        pan: 0.5,
        tilt: -0.5,
        zoom: 0.25,
    })
    .unwrap();
    assert_eq!(
        c.ptz_position().unwrap(),
        Pose {
            pan: 0.5,
            tilt: -0.5,
            zoom: 0.25
        }
    );
    c.ptz_velocity(1.0, 0.0, -0.5).unwrap();
    c.set(Control::WbRedGain, 0.7).unwrap();
    c.set(Control::WbBlueGain, 0.3).unwrap();
    c.set(Control::Iris, 0.2).unwrap();
    c.set(Control::Exposure, 0.9).unwrap();
    c.set_auto(Control::WbRedGain, true).unwrap();
    c.set_auto(Control::Focus, true).unwrap();
    c.set_auto(Control::Gain, true).unwrap();
    c.preset_store(7).unwrap();
    c.preset_recall(7).unwrap();
    assert_eq!(
        *calls.lock().unwrap(),
        vec![
            NdiCall::PanTilt(0.5, -0.5),
            NdiCall::Zoom(0.25),
            NdiCall::PanTiltSpeed(1.0, 0.0),
            NdiCall::ZoomSpeed(-0.5),
            NdiCall::WbManual(0.7, 0.5),
            NdiCall::WbManual(0.7, 0.3),
            NdiCall::ExposureManualV2(0.2, 0.5, 0.5),
            NdiCall::ExposureManualV2(0.2, 0.5, 0.9),
            NdiCall::WbAuto,
            NdiCall::AutoFocus,
            NdiCall::ExposureAuto,
            NdiCall::StorePreset(7),
            NdiCall::RecallPreset(7, 1.0),
        ]
    );
    assert!(matches!(
        c.set(Control::Focus, 1.5),
        Err(CamError::OutOfRange { .. })
    ));
    assert!(matches!(
        c.preset_recall(100),
        Err(CamError::OutOfRange { .. })
    ));
    assert!(matches!(
        c.set(Control::Contrast, 0.5),
        Err(CamError::Unsupported(_))
    ));
    // Unsupported senders report nothing; refusing senders give friendly errors.
    let mut none = NdiPtzCamera::new(
        FakeNdi {
            supported: false,
            ..FakeNdi::default()
        },
        "plain",
    );
    assert_eq!(none.capabilities().unwrap(), Caps::default());
    let mut refuse = NdiPtzCamera::new(
        FakeNdi {
            supported: true,
            refuse: true,
            ..FakeNdi::default()
        },
        "x",
    );
    assert!(matches!(
        refuse.ptz_goto(Pose::default()),
        Err(CamError::Rejected(_))
    ));
}

#[test]
fn match_auto_picks_the_on_air_camera_and_runs_in_one_press() {
    let mut rig = CameraRig::new();
    rig.add("a", "A", "uvc", Box::new(FakeUvc::empty("a")));
    assert_eq!(
        press(&mut rig, 0, "match_auto", json!({}))["ok"],
        false,
        "one camera has nothing to match"
    );
    rig.add("b", "B", "uvc", Box::new(FakeUvc::empty("b")));
    rig.set_on_air("b", true);
    let r = press(&mut rig, 0, "match_auto", json!({}));
    assert_eq!(r["ok"], true);
    assert_eq!(cam(&r, "b")["matchState"], "reference");
    assert_eq!(r["state"]["status"], "Matching 0 to b");
}
