//! Adding and removing cameras through presses, against simulators for each route.

use serde_json::{json, Value};
use studio_camera::factory::standard;
use studio_camera::onvif::sim::SimOnvif;
use studio_camera::surface::CameraRig;
use studio_camera::vendor::sim::{AuthMode, SimHttpCamera, Vendor};
use studio_camera::visca::sim::{shared, UdpServer};
use studio_core::ui::dispatch;

fn rig() -> CameraRig {
    let mut r = CameraRig::new();
    r.set_factory(standard(Box::new(|acct| match acct {
        "cam-onvif" => Some("admin:secret".into()),
        "cam-axis" => Some("admin:s3cret".into()),
        _ => None,
    })));
    r
}

fn press(r: &mut CameraRig, id: &str, arg: Value) -> Value {
    dispatch(r, 0, &json!({"op": "press", "id": id, "arg": arg}))
}

fn item<'a>(s: &'a Value, id: &str) -> Option<&'a Value> {
    s["state"]["items"]
        .as_array()?
        .iter()
        .find(|i| i["kind"] == "camera" && i["id"] == id)
}

#[test]
fn every_route_adds_a_working_camera_with_only_its_own_controls() {
    let mut r = rig();
    // VISCA over IP.
    let visca = UdpServer::start(shared());
    let reply = press(
        &mut r,
        "cam_add",
        json!({"type": "visca", "address": format!("127.0.0.1:{}", visca.port), "name": "Wide", "id": "wide"}),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    let w = item(&reply, "wide").unwrap();
    assert_eq!(w["name"], "Wide");
    assert_eq!(w["type"], "ip");
    assert!(w["controls"]["zoom"].is_object() && w["ptz"].is_object());
    // ONVIF, with the password coming from the credential store account (never typed in the press).
    let onvif = SimOnvif::start();
    let reply = press(
        &mut r,
        "cam_add",
        json!({"type": "onvif", "xaddr": onvif.device_url(), "credential_account": "cam-onvif", "id": "ov"}),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    assert!(item(&reply, "ov").unwrap()["controls"]["wb_red"].is_object());
    // Vendor HTTP, brand recognised from the camera.
    let axis = SimHttpCamera::start(Vendor::Axis, AuthMode::Digest);
    let reply = press(
        &mut r,
        "cam_add",
        json!({"type": "vendor", "address": axis.base(), "credential_account": "cam-axis", "id": "ax"}),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    let a = item(&reply, "ax").unwrap();
    assert_eq!(a["name"], "Axis (VAPIX)");
    assert!(a["controls"]["brightness"].is_object() && a["controls"]["iris"].is_null());
    assert_eq!(
        a["dashboard"],
        json!({"url": format!("{}/", axis.base()), "title": "Axis (VAPIX)", "embeddable": true})
    );
    assert!(item(&reply, "ov").unwrap()["dashboard"]["url"]
        .as_str()
        .unwrap()
        .starts_with("http://127.0.0.1:"));
    assert!(
        item(&reply, "wide").unwrap()["dashboard"].is_null(),
        "VISCA cameras have no web page we know of"
    );
    // Digital zoom only.
    let reply = press(
        &mut r,
        "cam_add",
        json!({"type": "digital", "id": "d", "max_zoom": 2}),
    );
    assert_eq!(reply["ok"], true);
    assert_eq!(item(&reply, "d").unwrap()["controls"], json!({}));
    // And the added camera is controllable through the same surface.
    let reply = press(
        &mut r,
        "cam_set",
        json!({"id": "ax", "control": "brightness", "value": 61}),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(
        item(&reply, "ax").unwrap()["controls"]["brightness"]["value"],
        61.0
    );
    assert_eq!(axis.state.lock().unwrap().values["Brightness"], 61.0);
}

#[test]
fn bad_additions_say_why_and_change_nothing() {
    let mut r = rig();
    let axis = SimHttpCamera::start(Vendor::Axis, AuthMode::Digest);
    for (arg, needle) in [
        (json!({"type": "teleporter"}), "not a kind of camera"),
        (json!({}), "which kind"),
        (json!({"type": "visca"}), "address"),
        (
            json!({"type": "visca", "serial": "/dev/does-not-exist"}),
            "does-not-exist",
        ),
        (
            json!({"type": "visca", "serial": "/dev/null", "baud": 9600}),
            if cfg!(unix) {
                "not a serial port"
            } else {
                "null"
            },
        ),
        (json!({"type": "uvc", "device": "/dev/does-not-exist"}), ""),
        (
            json!({"type": "vendor", "address": axis.base(), "user": "admin", "password": "wrong"}),
            "sign-in",
        ),
        (
            json!({"type": "vendor", "address": axis.base(), "user": "admin", "password": "s3cret", "profile": "nope"}),
            "no camera profile",
        ),
        (
            json!({"type": "vendor", "address": axis.base(), "credential_account": "unknown-account"}),
            "sign-in",
        ),
        (
            json!({"type": "onvif", "xaddr": "http://127.0.0.1:9/onvif/device_service", "user": "a", "password": "b"}),
            "",
        ),
    ] {
        let reply = press(&mut r, "cam_add", arg);
        assert_eq!(reply["ok"], false, "{reply}");
        assert!(reply["error"].as_str().unwrap().contains(needle), "{reply}");
    }
    let s = dispatch(&mut r, 0, &json!({"op": "state"}));
    assert_eq!(
        s["state"]["items"].as_array().unwrap().len(),
        1,
        "only the match item: {s}"
    );
    // Without a factory the press says it is not set up.
    let mut bare = CameraRig::new();
    assert_eq!(
        press(&mut bare, "cam_add", json!({"type": "digital"}))["ok"],
        false
    );
}

#[test]
fn a_camera_cannot_be_added_twice_and_can_be_removed() {
    let mut r = rig();
    assert_eq!(
        press(&mut r, "cam_add", json!({"type": "digital", "id": "d"}))["ok"],
        true
    );
    let again = press(&mut r, "cam_add", json!({"type": "digital", "id": "d"}));
    assert!(again["error"].as_str().unwrap().contains("already added"));
    // The default id comes from the type and address, so the same camera is not added twice.
    assert_eq!(
        press(&mut r, "cam_add", json!({"type": "digital", "device": "x"}))["ok"],
        true
    );
    assert_eq!(
        press(&mut r, "cam_add", json!({"type": "digital", "device": "x"}))["ok"],
        false
    );
    let removed = press(&mut r, "cam_remove", json!({"id": "d"}));
    assert_eq!(removed["ok"], true);
    assert!(item(&removed, "d").is_none());
    assert_eq!(press(&mut r, "cam_remove", json!({"id": "d"}))["ok"], false);
}
