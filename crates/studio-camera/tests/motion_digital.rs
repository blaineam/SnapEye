use studio_camera::control::*;
use studio_camera::digital::*;
use studio_camera::fake::FakeUvc;
use studio_camera::motion::*;

#[test]
fn moves_ease_in_and_out_and_respect_the_speed_limit() {
    let lim = MoveLimits {
        pan_tilt_per_s: 0.5,
        zoom_per_s: 0.5,
        min_duration_s: 0.2,
    };
    let mv = SmoothMove::plan(
        Pose::default(),
        Pose {
            pan: 1.0,
            tilt: 0.0,
            zoom: 0.0,
        },
        lim,
    );
    let dt = 0.01;
    let n = (mv.duration_s / dt).ceil() as usize;
    let mut prev = mv.pose_at(0.0);
    let mut peak = 0.0f32;
    let mut first = 0.0;
    for i in 1..=n {
        let p = mv.pose_at(i as f32 * dt);
        assert!(p.pan >= prev.pan, "monotone");
        let v = (p.pan - prev.pan) / dt;
        peak = peak.max(v);
        if i == 1 {
            first = v;
        }
        prev = p;
    }
    assert!(peak <= 0.5 * 1.01, "peak speed {peak} over the 0.5 limit");
    assert!(peak > 0.45, "and it does use the limit: {peak}");
    assert!(first < 0.02, "starts gently: {first}");
    assert_eq!(
        mv.pose_at(mv.duration_s),
        Pose {
            pan: 1.0,
            tilt: 0.0,
            zoom: 0.0
        }
    );
    assert_eq!(mv.pose_at(0.0), Pose::default());
    // A tiny move still takes the minimum time, and no move at all ends where it began.
    let tiny = SmoothMove::plan(
        Pose::default(),
        Pose {
            pan: 0.001,
            ..Pose::default()
        },
        lim,
    );
    assert!(tiny.duration_s >= 0.2);
}

#[test]
fn the_slowest_axis_sets_the_pace_for_all() {
    let lim = MoveLimits {
        pan_tilt_per_s: 1.0,
        zoom_per_s: 0.1,
        min_duration_s: 0.1,
    };
    let mv = SmoothMove::plan(
        Pose::default(),
        Pose {
            pan: 0.1,
            tilt: 0.0,
            zoom: 1.0,
        },
        lim,
    );
    assert!((mv.duration_s - 18.75).abs() < 0.01, "{}", mv.duration_s);
    let mid = mv.pose_at(mv.duration_s / 2.0);
    assert!(
        (mid.zoom - 0.5).abs() < 1e-4 && (mid.pan - 0.05).abs() < 1e-4,
        "axes stay in step: {mid:?}"
    );
}

#[test]
fn a_runner_stops_at_the_target_and_reports_progress() {
    let mut cam = FakeUvc::webcam();
    let mv = SmoothMove::plan(
        Pose::default(),
        Pose {
            zoom: 1.0,
            ..Pose::default()
        },
        MoveLimits::default(),
    );
    let mut r = MoveRunner::new(mv);
    assert_eq!(r.progress(), 0.0);
    while !r.done() {
        r.tick(&mut cam, 0.25).unwrap();
    }
    assert_eq!(r.progress(), 1.0);
    assert_eq!(cam.pose.zoom, 1.0);
    // The camera's own zoom control followed to its maximum.
    assert_eq!(cam.get(Control::Zoom).unwrap().value, 500.0);
}

#[test]
fn fake_device_enforces_ranges_steps_and_auto() {
    let mut f = FakeUvc::webcam();
    let caps = f.capabilities().unwrap();
    assert!(caps.supports(Control::WhiteBalance) && caps.has_auto(Control::WhiteBalance));
    assert!(!caps.supports(Control::Iris) && !caps.ptz.pan_tilt);
    assert!(!caps.has_auto(Control::Brightness));
    f.set(Control::WhiteBalance, 5230.0).unwrap();
    assert_eq!(
        f.get(Control::WhiteBalance).unwrap(),
        Reading {
            value: 5200.0,
            auto: false
        },
        "snaps to the 100 K step"
    );
    f.set_auto(Control::WhiteBalance, true).unwrap();
    assert!(f.get(Control::WhiteBalance).unwrap().auto);
    assert!(matches!(
        f.set(Control::WhiteBalance, 9000.0),
        Err(CamError::OutOfRange { .. })
    ));
    assert!(matches!(
        f.set_auto(Control::Brightness, true),
        Err(CamError::Unsupported(_))
    ));
    assert!(matches!(
        f.set(Control::Iris, 1.0),
        Err(CamError::Unsupported(_))
    ));
    assert!(matches!(
        f.ptz_goto(Pose {
            pan: 0.3,
            ..Pose::default()
        }),
        Err(CamError::Unsupported(_))
    ));
    f.fail_next = Some(CamError::Timeout);
    assert_eq!(f.get(Control::Gain), Err(CamError::Timeout));
    assert!(f.get(Control::Gain).is_ok(), "the fault was one-shot");
}

#[test]
fn digital_zoom_crops_around_the_pan_and_tilt() {
    let mut d = DigitalPtz::new(4.0);
    let c = d.crop();
    assert_eq!(
        (c.left, c.top, c.right, c.bottom),
        (0.0, 0.0, 0.0, 0.0),
        "no zoom, no crop"
    );
    d.pose = Pose {
        pan: 0.0,
        tilt: 0.0,
        zoom: 1.0,
    };
    assert!((d.visible() - 0.25).abs() < 1e-6);
    let c = d.crop();
    assert!(
        (c.left - 0.375).abs() < 1e-6
            && (c.right - 0.375).abs() < 1e-6
            && (c.top - 0.375).abs() < 1e-6,
        "centred: {c:?}"
    );
    d.pose.pan = 1.0;
    d.pose.tilt = -1.0;
    let c = d.crop();
    assert!(
        (c.left - 0.75).abs() < 1e-6 && c.right.abs() < 1e-6,
        "full pan right: {c:?}"
    );
    assert!(
        c.top.abs() < 1e-6 && (c.bottom - 0.75).abs() < 1e-6,
        "full tilt up: {c:?}"
    );
    // The window is always inside the picture and as wide as it should be.
    for z in [0.0f32, 0.3, 0.7, 1.0] {
        for p in [-1.0f32, 0.0, 1.0] {
            d.pose = Pose {
                pan: p,
                tilt: p,
                zoom: z,
            };
            let c = d.crop();
            assert!(c.left >= 0.0 && c.right >= -1e-6 && c.top >= 0.0 && c.bottom >= -1e-6);
            assert!((1.0 - c.left - c.right - d.visible()).abs() < 1e-5);
        }
    }
}

#[test]
fn a_webcam_without_pan_gets_it_digitally_and_presets_work() {
    let mut cam = WithDigitalFallback::new(FakeUvc::webcam(), 3.0);
    let caps = cam.capabilities().unwrap();
    assert!(
        caps.ptz.pan_tilt && caps.ptz.zoom,
        "the UI sees pan/tilt and zoom"
    );
    // Zoom is optical (the webcam has it), pan is digital.
    cam.ptz_goto(Pose {
        pan: 0.5,
        tilt: 0.0,
        zoom: 1.0,
    })
    .unwrap();
    assert_eq!(cam.inner.pose.zoom, 1.0, "optical zoom used");
    assert_eq!(cam.digital.ptz.pose.zoom, 0.0, "digital zoom not used");
    assert_eq!(cam.digital.ptz.pose.pan, 0.5);
    // The visible fraction is 1 (no digital zoom) so there is no spare room to slide into.
    assert_eq!(cam.crop().left, 0.0);
    cam.preset_store(2).unwrap();
    cam.ptz_goto(Pose::default()).unwrap();
    cam.preset_recall(2).unwrap();
    assert_eq!(cam.digital.ptz.pose.pan, 0.5);
    assert_eq!(cam.ptz_position().unwrap().zoom, 1.0);
    // A camera with no zoom at all falls back to the crop for zoom too.
    let mut bare = WithDigitalFallback::new(FakeUvc::empty("bare"), 2.0);
    bare.ptz_goto(Pose {
        pan: 0.0,
        tilt: 0.0,
        zoom: 1.0,
    })
    .unwrap();
    assert!((bare.crop().left - 0.25).abs() < 1e-6, "{:?}", bare.crop());
    bare.ptz_velocity(0.0, 0.0, 0.0).unwrap();
}
