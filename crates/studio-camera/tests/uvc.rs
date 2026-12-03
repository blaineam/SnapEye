use studio_camera::control::*;
use studio_camera::uvc::*;

#[test]
fn v4l2_tables_cover_every_control_that_has_a_standard_id_and_never_collide() {
    let mut seen = std::collections::BTreeMap::new();
    for c in Control::ALL {
        match (c, v4l2_cid(c)) {
            (Control::WbRedGain | Control::WbBlueGain, id) => {
                assert_eq!(id, None, "V4L2 has no red/blue gain pair")
            }
            (_, Some(id)) => {
                assert!(id >= 0x0098_0000, "{c:?} {id:#x}");
                assert_eq!(seen.insert(id, c), None, "{c:?} collides");
            }
            (_, None) => panic!("{c:?} should have a V4L2 id"),
        }
    }
    // Spot checks against linux/v4l2-controls.h.
    assert_eq!(v4l2_cid(Control::Brightness), Some(0x0098_0900));
    assert_eq!(v4l2_cid(Control::Contrast), Some(0x0098_0901));
    assert_eq!(v4l2_cid(Control::Zoom), Some(0x009a_090d));
    assert_eq!(v4l2_cid(Control::Focus), Some(0x009a_090a));
    assert_eq!(v4l2_auto_cid(Control::Focus), Some(0x009a_090c));
    assert_eq!(v4l2_auto_cid(Control::Brightness), None);
}

#[test]
fn a_skeleton_backend_claims_nothing() {
    let mut n = NotYet {
        platform: "Linux",
        device: "/dev/video0".into(),
    };
    assert_eq!(n.capabilities().unwrap(), Caps::default());
    assert!(matches!(
        n.set(Control::Zoom, 1.0),
        Err(CamError::Unsupported(_))
    ));
    assert!(n.name().contains("/dev/video0"));
}

#[cfg(windows)]
#[test]
fn opening_a_camera_that_is_not_there_is_an_error_not_a_crash() {
    // CI runners have no camera; this is the path every user without one takes.
    assert!(studio_camera::uvc::win::WinUvc::open(Some("definitely-not-a-camera-0xDEAD")).is_err());
}
