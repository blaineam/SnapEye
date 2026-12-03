//! ONVIF against a simulated server over real TCP: WS-Security, clock skew, PTZ, presets, imaging.

use studio_camera::control::*;
use studio_camera::onvif::sim::SimOnvif;
use studio_camera::onvif::*;

fn creds() -> Option<Credentials> {
    Some(Credentials {
        user: "admin".into(),
        password: "secret".into(),
    })
}

fn connect(sim: &SimOnvif) -> OnvifCamera<HttpTransport> {
    // Nonces never repeat across drivers (the camera refuses a repeat).
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
    OnvifCamera::connect(HttpTransport::default(), &sim.device_url(), creds())
        .expect("connects")
        .with_nonce(|| {
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let mut v = vec![7u8; 12];
            v.extend_from_slice(&n.to_be_bytes());
            v
        })
}

#[test]
fn the_password_digest_matches_the_ws_security_specification_example() {
    // OASIS WS-Security UsernameToken Profile 1.0, section 3.1 example.
    use base64::Engine;
    let nonce = base64::engine::general_purpose::STANDARD
        .decode("LKqI6G/AikKCQrN0zqZFlg==")
        .unwrap();
    assert_eq!(
        password_digest(&nonce, "2010-09-16T07:50:45Z", "userpassword"),
        "tuOSpGlFlIXsozq4HFNeeGeFLEI="
    );
}

#[test]
fn time_formatting_round_trips_and_handles_leap_days() {
    for t in [
        0i64,
        951_782_400, /* 2000-02-29 */
        1_700_000_000,
        1_796_000_000,
        4_102_444_799,
    ] {
        assert_eq!(parse_utc(&format_utc(t)), Some(t), "{t}");
    }
    assert_eq!(format_utc(951_782_400), "2000-02-29T00:00:00Z");
    assert_eq!(format_utc(1_700_000_000), "2023-11-14T22:13:20Z");
    assert_eq!(parse_utc("2023-11-14T22:13:20.123Z"), Some(1_700_000_000));
    assert_eq!(parse_utc("garbage"), None);
}

#[test]
fn credentials_come_from_user_colon_password() {
    assert_eq!(
        Credentials::parse("admin:p:w"),
        Some(Credentials {
            user: "admin".into(),
            password: "p:w".into()
        })
    );
    assert_eq!(Credentials::parse("nocolon"), None);
}

#[test]
fn http_replies_are_parsed_including_chunks_and_faults() {
    assert_eq!(
        parse_http_response(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi").unwrap(),
        "hi"
    );
    assert_eq!(
        parse_http_response(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n").unwrap(),
        "abcde"
    );
    assert_eq!(
        parse_http_response(b"HTTP/1.1 401 Unauthorized\r\n\r\n"),
        Err(CamError::Unauthorized)
    );
    assert!(parse_http_response(b"HTTP/1.1 500 Oops\r\n\r\n<x/>").is_err());
    assert!(parse_http_response(b"HTTP/1.1 500 Oops\r\n\r\n<Fault/>").is_ok());
    assert!(parse_http_response(b"junk").is_err());
    assert!(split_url("https://x/y").is_err());
    assert_eq!(
        split_url("http://10.0.0.5/onvif/device_service").unwrap(),
        ("10.0.0.5:80".into(), "/onvif/device_service".into())
    );
}

#[test]
fn xml_trees_handle_namespaces_entities_and_attributes() {
    let t = xml::parse(
        "<a:Root xmlns:a=\"u\"><a:Item id=\"1\">x &amp; y</a:Item><Empty k=\"v\"/></a:Root>",
    )
    .unwrap();
    assert_eq!(t.name, "Root");
    assert_eq!(t.text_of("Item"), Some("x & y"));
    assert_eq!(t.find("Item").unwrap().attr("id"), Some("1"));
    assert_eq!(t.find("Empty").unwrap().attr("k"), Some("v"));
    assert!(xml::parse("<a><b></a>").is_err());
    assert!(xml::parse("").is_err());
}

#[test]
fn connecting_finds_services_profile_and_signs_requests() {
    let sim = SimOnvif::start();
    let mut c = connect(&sim);
    assert_eq!(c.profile_token(), "profile_1");
    let caps = c.capabilities().unwrap();
    assert!(caps.ptz.pan_tilt && caps.ptz.zoom && caps.ptz.presets > 0);
    for k in [
        Control::Brightness,
        Control::Contrast,
        Control::Saturation,
        Control::Sharpness,
        Control::Exposure,
        Control::Gain,
        Control::Iris,
        Control::WbRedGain,
        Control::WbBlueGain,
        Control::Focus,
    ] {
        assert!(caps.supports(k), "{k:?}");
    }
    assert!(
        caps.has_auto(Control::WbRedGain)
            && caps.has_auto(Control::Exposure)
            && caps.has_auto(Control::Focus)
    );
    assert!(!caps.has_auto(Control::Brightness));
    assert_eq!(caps.range(Control::WbRedGain).unwrap().max, 255.0);
    let st = sim.state.lock().unwrap();
    assert_eq!(st.auth_failures, 0);
    let a = st.actions();
    assert_eq!(
        &a[..3],
        ["GetSystemDateAndTime", "GetCapabilities", "GetProfiles"],
        "{a:?}"
    );
    assert!(a.contains(&"GetOptions"));
}

#[test]
fn wrong_password_and_missing_credentials_are_refused() {
    let sim = SimOnvif::start();
    let bad = Credentials {
        user: "admin".into(),
        password: "nope".into(),
    };
    assert!(matches!(
        OnvifCamera::connect(HttpTransport::default(), &sim.device_url(), Some(bad)),
        Err(CamError::Unauthorized)
    ));
    assert!(matches!(
        OnvifCamera::connect(HttpTransport::default(), &sim.device_url(), None),
        Err(CamError::Unauthorized)
    ));
    assert!(sim.state.lock().unwrap().auth_failures >= 2);
    // A camera with no authentication needs none.
    sim.state.lock().unwrap().require_auth = false;
    assert!(OnvifCamera::connect(HttpTransport::default(), &sim.device_url(), None).is_ok());
}

#[test]
fn a_camera_with_the_wrong_clock_still_accepts_the_token() {
    let sim = SimOnvif::start();
    sim.state.lock().unwrap().clock_skew = 3 * 3600 + 17; // three hours and some off
    let mut c = connect(&sim);
    c.ptz_goto(Pose {
        pan: 0.1,
        tilt: 0.1,
        zoom: 0.1,
    })
    .unwrap();
    assert_eq!(
        sim.state.lock().unwrap().auth_failures,
        0,
        "the camera's own time was used in `Created`"
    );
}

#[test]
fn a_replayed_nonce_is_refused_by_the_camera() {
    let sim = SimOnvif::start();
    // A client that reuses one nonce: the second signed request fails.
    let r = OnvifCamera::connect(HttpTransport::default(), &sim.device_url(), creds());
    let mut c = r.map(|c| c.with_nonce(|| vec![9; 16]));
    match c.as_mut() {
        Ok(cam) => {
            let first = cam.ptz_goto(Pose::default());
            let second = cam.ptz_goto(Pose::default());
            assert!(first.is_ok());
            assert_eq!(second, Err(CamError::Unauthorized), "same nonce twice");
        }
        Err(e) => panic!("{e}"),
    }
}

#[test]
fn ptz_moves_stops_presets_and_position() {
    let sim = SimOnvif::start();
    let mut c = connect(&sim);
    c.ptz_goto(Pose {
        pan: 0.5,
        tilt: -0.25,
        zoom: 0.75,
    })
    .unwrap();
    let p = c.ptz_position().unwrap();
    assert_eq!((p.pan, p.tilt, p.zoom), (0.5, -0.25, 0.75));
    c.ptz_velocity(0.5, 0.0, 0.0).unwrap();
    assert_eq!(sim.state.lock().unwrap().velocity, (0.5, 0.0, 0.0));
    sim.state.lock().unwrap().advance(1.0);
    assert!(c.ptz_position().unwrap().pan > 0.5);
    c.ptz_stop().unwrap();
    assert_eq!(sim.state.lock().unwrap().velocity, (0.0, 0.0, 0.0));
    assert!(sim.state.lock().unwrap().actions().contains(&"Stop"));
    // Presets round trip, and storing the same slot again updates it instead of adding another.
    c.ptz_goto(Pose {
        pan: 0.2,
        tilt: 0.2,
        zoom: 0.2,
    })
    .unwrap();
    c.preset_store(4).unwrap();
    c.ptz_goto(Pose::default()).unwrap();
    c.preset_recall(4).unwrap();
    assert_eq!(
        c.ptz_position().unwrap(),
        Pose {
            pan: 0.2,
            tilt: 0.2,
            zoom: 0.2
        }
    );
    c.ptz_goto(Pose {
        pan: -0.2,
        tilt: 0.0,
        zoom: 0.0,
    })
    .unwrap();
    c.preset_store(4).unwrap();
    assert_eq!(sim.state.lock().unwrap().presets.len(), 1);
    assert_eq!(sim.state.lock().unwrap().presets[0].1, "se-4");
    // A new driver (a restart) learns the camera's presets by name.
    let mut c2 = connect(&sim);
    c2.ptz_goto(Pose::default()).unwrap();
    c2.preset_recall(4).unwrap();
    assert_eq!(c2.ptz_position().unwrap().pan, -0.2);
    assert!(matches!(c2.preset_recall(9), Err(CamError::Rejected(_))));
    // Out-of-range positions are the camera's fault to report.
    assert!(matches!(
        c.ptz_goto(Pose {
            pan: 0.0,
            tilt: 0.0,
            zoom: 0.5
        }),
        Ok(())
    ));
}

#[test]
fn imaging_controls_and_auto_modes() {
    let sim = SimOnvif::start();
    let mut c = connect(&sim);
    c.set(Control::Brightness, 70.0).unwrap();
    assert_eq!(c.get(Control::Brightness).unwrap().value, 70.0);
    c.set(Control::WbRedGain, 200.0).unwrap();
    c.set(Control::WbBlueGain, 60.0).unwrap();
    {
        let s = sim.state.lock().unwrap();
        assert_eq!((s.values["CrGain"], s.values["CbGain"]), (200.0, 60.0));
        assert_eq!(
            s.wb_mode, "MANUAL",
            "setting a gain turns auto white balance off"
        );
    }
    let r = c.get(Control::WbRedGain).unwrap();
    assert_eq!((r.value, r.auto), (200.0, false));
    c.set_auto(Control::WbRedGain, true).unwrap();
    assert!(c.get(Control::WbRedGain).unwrap().auto);
    c.set(Control::Gain, 12.0).unwrap();
    assert_eq!(sim.state.lock().unwrap().exposure_mode, "MANUAL");
    c.set_auto(Control::Exposure, true).unwrap();
    assert_eq!(sim.state.lock().unwrap().exposure_mode, "AUTO");
    c.set_auto(Control::Focus, false).unwrap();
    assert_eq!(sim.state.lock().unwrap().focus_mode, "MANUAL");
    assert!(matches!(
        c.set(Control::Brightness, 101.0),
        Err(CamError::OutOfRange { .. })
    ));
    assert!(matches!(
        c.set_auto(Control::Brightness, true),
        Err(CamError::Unsupported(_))
    ));
    assert!(
        matches!(
            c.set(Control::WhiteBalance, 5000.0),
            Err(CamError::Unsupported(_))
        ),
        "no kelvin on ONVIF"
    );
}

#[test]
fn a_camera_without_ptz_or_imaging_reports_exactly_that() {
    let sim = SimOnvif::start();
    {
        let mut s = sim.state.lock().unwrap();
        s.has_ptz = false;
        s.has_imaging = false;
    }
    let mut c = connect(&sim);
    let caps = c.capabilities().unwrap();
    assert_eq!(caps, Caps::default());
    assert!(matches!(
        c.ptz_goto(Pose::default()),
        Err(CamError::Unsupported(_))
    ));
    assert!(matches!(
        c.set(Control::Brightness, 1.0),
        Err(CamError::Unsupported(_))
    ));
}

#[test]
fn camera_faults_drops_and_slow_answers_are_errors_not_hangs() {
    let sim = SimOnvif::start();
    let mut c = connect(&sim);
    sim.state.lock().unwrap().fault_next = Some("Invalid position".into());
    match c.ptz_goto(Pose::default()) {
        Err(CamError::Rejected(m)) => assert!(m.contains("Invalid position"), "{m}"),
        other => panic!("{other:?}"),
    }
    sim.state.lock().unwrap().drop_next = true;
    assert!(c.ptz_goto(Pose::default()).is_err());
    // A slow camera against a short timeout.
    let mut c = OnvifCamera::connect(
        HttpTransport {
            timeout: std::time::Duration::from_millis(300),
        },
        &sim.device_url(),
        creds(),
    )
    .unwrap();
    sim.state.lock().unwrap().delay = std::time::Duration::from_millis(800);
    assert_eq!(c.ptz_goto(Pose::default()), Err(CamError::Timeout));
    // Nothing listening at all.
    drop(sim);
    assert!(OnvifCamera::connect(
        HttpTransport {
            timeout: std::time::Duration::from_millis(300)
        },
        "http://127.0.0.1:9/x",
        creds()
    )
    .is_err());
}

#[test]
fn smooth_moves_over_onvif_are_monotone() {
    use studio_camera::motion::*;
    let sim = SimOnvif::start();
    let mut c = connect(&sim);
    let mv = SmoothMove::plan(
        Pose::default(),
        Pose {
            pan: -0.6,
            tilt: 0.3,
            zoom: 0.5,
        },
        MoveLimits {
            min_duration_s: 0.5,
            ..MoveLimits::default()
        },
    );
    let mut run = MoveRunner::new(mv);
    let mut last = Pose::default();
    while !run.done() {
        let p = run.tick(&mut c, 0.5).unwrap();
        assert!(
            p.pan <= last.pan + 1e-6 && p.tilt >= last.tilt - 1e-6 && p.zoom >= last.zoom - 1e-6
        );
        last = p;
    }
    let s = sim.state.lock().unwrap();
    assert_eq!((s.pan, s.tilt, s.zoom), (-0.6, 0.3, 0.5));
}
