use studio_camera::control::*;
use studio_camera::uvc::*;
use studio_camera::v4l2::*;

const BASE: u32 = 0x0098_0900;
const CAM: u32 = 0x009a_0900;

fn cam() -> V4l2Camera<FakeV4l2> {
    V4l2Camera::new(FakeV4l2::webcam(), "/dev/video0")
}

#[test]
fn ioctl_numbers_match_the_kernel_header_values() {
    // linux/videodev2.h on x86-64, Arm and RISC-V (sizes: v4l2_queryctrl 68, v4l2_control 8).
    assert_eq!(VIDIOC_QUERYCTRL, 0xC044_5624);
    assert_eq!(VIDIOC_G_CTRL, 0xC008_561B);
    assert_eq!(VIDIOC_S_CTRL, 0xC008_561C);
}

#[test]
fn white_balance_temperature_is_in_the_user_class() {
    assert_eq!(v4l2_cid(Control::WhiteBalance), Some(BASE + 26));
    assert_eq!(v4l2_auto_cid(Control::WhiteBalance), Some(BASE + 12));
    assert_eq!(v4l2_auto_cid(Control::Exposure), Some(CAM + 1));
}

#[test]
fn capabilities_come_from_what_the_driver_reports() {
    let caps = cam().capabilities().unwrap();
    for c in [
        Control::Brightness,
        Control::Contrast,
        Control::Saturation,
        Control::Sharpness,
        Control::Gain,
        Control::WhiteBalance,
        Control::Exposure,
        Control::Focus,
        Control::Zoom,
    ] {
        assert!(caps.supports(c), "{c:?}");
    }
    assert!(!caps.supports(Control::Iris), "driver has no iris");
    assert!(!caps.supports(Control::Pan));
    assert!(caps.has_auto(Control::WhiteBalance));
    assert!(caps.has_auto(Control::Exposure));
    assert!(caps.has_auto(Control::Focus));
    assert!(!caps.has_auto(Control::Brightness));
    let wb = caps.range(Control::WhiteBalance).unwrap();
    assert_eq!((wb.min, wb.max), (2800.0, 6500.0));
    assert_eq!(caps.range(Control::Focus).unwrap().step, 5.0);
    assert!(caps.ptz.zoom && caps.ptz.absolute);
    assert!(!caps.ptz.pan_tilt && !caps.ptz.velocity);
}

#[test]
fn disabled_controls_are_not_offered() {
    let mut f = FakeV4l2::webcam();
    f.controls.get_mut(&(BASE + 24)).unwrap().0.disabled = true;
    let caps = V4l2Camera::new(f, "x").capabilities().unwrap();
    assert!(!caps.supports(Control::Sharpness));
}

#[test]
fn setting_exposure_turns_auto_off_first_and_succeeds() {
    let mut c = cam();
    assert!(c.get(Control::Exposure).unwrap().auto);
    c.set(Control::Exposure, 400.0).unwrap();
    let log = &c.io().log;
    assert_eq!(log[0], (CAM + 1, EXPOSURE_MANUAL));
    assert_eq!(log[1], (CAM + 2, 400));
    let r = c.get(Control::Exposure).unwrap();
    assert!(!r.auto);
    assert_eq!(r.value, 400.0);
}

#[test]
fn auto_switches_use_each_controls_own_encoding() {
    let mut c = cam();
    c.set_auto(Control::Exposure, false).unwrap();
    c.set_auto(Control::WhiteBalance, false).unwrap();
    c.set_auto(Control::Focus, false).unwrap();
    assert_eq!(
        c.io().log,
        vec![(CAM + 1, EXPOSURE_MANUAL), (BASE + 12, 0), (CAM + 12, 0)]
    );
    c.set_auto(Control::Exposure, true).unwrap();
    assert_eq!(*c.io().log.last().unwrap(), (CAM + 1, EXPOSURE_AUTO));
    assert!(c.get(Control::Exposure).unwrap().auto);
    assert!(!c.get(Control::Focus).unwrap().auto);
    assert!(matches!(
        c.set_auto(Control::Brightness, true),
        Err(CamError::Unsupported(_))
    ));
}

#[test]
fn values_are_range_checked_and_snapped_to_the_step() {
    let mut c = cam();
    assert!(matches!(
        c.set(Control::WhiteBalance, 9000.0),
        Err(CamError::OutOfRange { .. })
    ));
    c.set(Control::Focus, 103.0).unwrap();
    assert_eq!(c.get(Control::Focus).unwrap().value, 105.0);
    assert!(matches!(
        c.set(Control::Iris, 1.0),
        Err(CamError::Unsupported(_))
    ));
    assert!(matches!(
        c.get(Control::Iris),
        Err(CamError::Unsupported(_))
    ));
}

#[test]
fn driver_errors_come_back_as_io_errors() {
    let mut c = cam();
    c.io().fail_next = Some(CamError::Io("ENODEV".into()));
    assert!(matches!(c.capabilities(), Err(CamError::Io(m)) if m == "ENODEV"));
}

#[test]
fn zoom_goto_and_position_round_trip() {
    let mut c = cam();
    c.ptz_goto(Pose {
        zoom: 0.5,
        ..Pose::default()
    })
    .unwrap();
    assert_eq!(c.get(Control::Zoom).unwrap().value, 300.0);
    assert!((c.ptz_position().unwrap().zoom - 0.5).abs() < 1e-3);
}

fn ptz_cam() -> V4l2Camera<FakeV4l2> {
    let mut f = FakeV4l2::webcam();
    f.add(CAM + 8, TYPE_INTEGER, -648000, 648000, 3600, 0); // pan absolute (arc seconds)
    f.add(CAM + 9, TYPE_INTEGER, -324000, 324000, 3600, 0);
    f.add(CAM + 32, TYPE_INTEGER, -1, 1, 1, 0); // pan speed
    f.add(CAM + 33, TYPE_INTEGER, -1, 1, 1, 0);
    f.add(CAM + 15, TYPE_INTEGER, -1, 1, 1, 0); // zoom continuous
    V4l2Camera::new(f, "ptz")
}

#[test]
fn pan_tilt_absolute_maps_minus_one_to_one_onto_the_range() {
    let mut c = ptz_cam();
    let caps = c.capabilities().unwrap();
    assert!(caps.ptz.pan_tilt && caps.ptz.velocity && caps.ptz.absolute);
    assert!(!caps.supports(Control::Pan), "pan lives in the ptz part");
    c.ptz_goto(Pose {
        pan: 1.0,
        tilt: -1.0,
        zoom: 0.0,
    })
    .unwrap();
    assert_eq!(c.io().controls[&(CAM + 8)].1, 648000);
    assert_eq!(c.io().controls[&(CAM + 9)].1, -324000);
    let p = c.ptz_position().unwrap();
    assert!((p.pan - 1.0).abs() < 1e-4 && (p.tilt + 1.0).abs() < 1e-4 && p.zoom == 0.0);
}

#[test]
fn velocity_uses_the_speed_controls_and_stop_zeroes_them() {
    let mut c = ptz_cam();
    c.ptz_velocity(1.0, -0.4, 0.9).unwrap();
    assert_eq!(c.io().controls[&(CAM + 32)].1, 1);
    assert_eq!(
        c.io().controls[&(CAM + 33)].1,
        0,
        "0.4 of a one-step range rounds to 0"
    );
    assert_eq!(c.io().controls[&(CAM + 15)].1, 1);
    c.ptz_stop().unwrap();
    for id in [CAM + 32, CAM + 33, CAM + 15] {
        assert_eq!(c.io().controls[&id].1, 0);
    }
    assert!(matches!(
        cam().ptz_velocity(1.0, 0.0, 0.0),
        Err(CamError::Unsupported(_))
    ));
}
