//! Vendor HTTP profiles against simulated cameras: exact requests (paths, query strings, bodies),
//! Basic/Digest/token sign-in, response parsing, capability discovery, errors and timeouts.

use std::time::Duration;

use studio_camera::control::*;
use studio_camera::http::*;
use studio_camera::onvif::Credentials;
use studio_camera::vendor::sim::{AuthMode, SimHttpCamera, Vendor};
use studio_camera::vendor::*;

fn creds(pw: &str) -> Option<Credentials> {
    Some(Credentials {
        user: "admin".into(),
        password: pw.into(),
    })
}

fn profile(id: &str) -> Profile {
    builtin().into_iter().find(|p| p.id == id).unwrap()
}

fn cam(sim: &SimHttpCamera, id: &str, pw: &str) -> HttpCamera<TcpHttp> {
    let client = Client::new(
        TcpHttp {
            timeout: Duration::from_secs(3),
        },
        creds(pw),
    );
    HttpCamera::new(client, &sim.base(), profile(id))
}

fn started(v: Vendor, a: AuthMode) -> SimHttpCamera {
    SimHttpCamera::start(v, a)
}

#[test]
fn builtin_profiles_are_valid_and_cover_the_brands() {
    let all = builtin();
    let ids: Vec<&str> = all.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["axis", "reolink", "dahua", "hikvision", "ptzoptics"]);
    for p in &all {
        p.check().unwrap();
        assert!(
            !p.docs.is_empty(),
            "{} says where its documentation is",
            p.id
        );
        assert!(p.dashboard.starts_with('/'));
    }
}

#[test]
fn a_bad_profile_is_refused_with_a_reason() {
    let base = serde_json::to_value(profile("axis")).unwrap();
    let mut p = base.clone();
    p["controls"][0]["control"] = "sparkle".into();
    assert!(Profile::from_json(&p.to_string())
        .unwrap_err()
        .contains("unknown control"));
    let mut p = base.clone();
    p["controls"][0]["min"] = 200.into();
    assert!(Profile::from_json(&p.to_string())
        .unwrap_err()
        .contains("bad range"));
    let mut p = base.clone();
    p["controls"][0]["set"]["path"] = "/x".into();
    assert!(Profile::from_json(&p.to_string())
        .unwrap_err()
        .contains("{value}"));
    let mut p = base;
    p["ptz"]["stop"] = serde_json::json!([]);
    assert!(Profile::from_json(&p.to_string())
        .unwrap_err()
        .contains("stop"));
    assert!(Profile::from_json("{").is_err());
}

#[test]
fn digest_matches_the_rfc_2617_example() {
    let h = "Digest realm=\"testrealm@host.com\", qop=\"auth,auth-int\", nonce=\"dcd98b7102dd2f0e8b11d0f600bfb0c093\", opaque=\"5ccc069c403ebaf9f0171e9517f40e41\"";
    let c = parse_digest(h).unwrap();
    assert!(c.qop_auth && c.algorithm == "MD5");
    let creds = Credentials {
        user: "Mufasa".into(),
        password: "Circle Of Life".into(),
    };
    let a = digest_header(&c, &creds, "GET", "/dir/index.html", 1, "0a4f113b");
    assert!(
        a.contains("response=\"6629fae49393a05397450978507c4ef1\""),
        "{a}"
    );
    assert!(
        a.contains("nc=00000001")
            && a.contains("cnonce=\"0a4f113b\"")
            && a.contains("opaque=\"5ccc069c403ebaf9f0171e9517f40e41\"")
    );
    assert_eq!(basic_header(&creds), "Basic TXVmYXNhOkNpcmNsZSBPZiBMaWZl");
    assert!(parse_digest("Basic realm=x").is_none());
    assert!(parse_digest("Digest nonce=\"x\"").is_none(), "no realm");
}

#[test]
fn axis_digest_sign_in_requests_and_parsing() {
    let sim = started(Vendor::Axis, AuthMode::Digest);
    let mut c = cam(&sim, "axis", "s3cret");
    let caps = c.capabilities().unwrap();
    for k in [
        Control::Brightness,
        Control::Contrast,
        Control::Saturation,
        Control::Sharpness,
    ] {
        assert!(caps.supports(k), "{k:?}");
    }
    assert!(caps.ptz.pan_tilt && caps.ptz.absolute && caps.ptz.presets > 0);
    // Exactly one 401 (the first), then every request is already signed.
    let log = sim.log();
    assert_eq!(log.iter().filter(|l| !l.authed).count(), 1, "{log:?}");
    assert!(log[1]
        .authorization
        .as_deref()
        .unwrap()
        .starts_with("Digest username=\"admin\""));
    sim.clear_log();
    c.set(Control::Brightness, 70.0).unwrap();
    c.set(Control::Sharpness, 20.0).unwrap();
    assert_eq!(
        sim.targets(),
        [
            "GET /axis-cgi/param.cgi?action=update&ImageSource.I0.Sensor.Brightness=70",
            "GET /axis-cgi/param.cgi?action=update&ImageSource.I0.Sensor.Sharpness=20"
        ]
    );
    assert_eq!(sim.state.lock().unwrap().values["Brightness"], 70.0);
    assert_eq!(c.get(Control::Brightness).unwrap().value, 70.0);
    sim.clear_log();
    c.ptz_velocity(0.5, -0.25, 0.0).unwrap();
    assert_eq!(
        sim.targets(),
        [
            "GET /axis-cgi/com/ptz.cgi?camera=1&continuouspantiltmove=50,-25",
            "GET /axis-cgi/com/ptz.cgi?camera=1&continuouszoommove=0"
        ]
    );
    sim.clear_log();
    c.ptz_stop().unwrap();
    assert_eq!(
        sim.targets(),
        [
            "GET /axis-cgi/com/ptz.cgi?camera=1&continuouspantiltmove=0,0",
            "GET /axis-cgi/com/ptz.cgi?camera=1&continuouszoommove=0"
        ]
    );
    sim.clear_log();
    c.ptz_goto(Pose {
        pan: 0.0,
        tilt: 0.5,
        zoom: 0.5,
    })
    .unwrap();
    assert_eq!(
        sim.targets(),
        ["GET /axis-cgi/com/ptz.cgi?camera=1&pan=0&tilt=45&zoom=5000"]
    );
    let p = c.ptz_position().unwrap();
    assert!(
        p.pan.abs() < 0.01 && (p.tilt - 0.5).abs() < 0.01 && (p.zoom - 0.5).abs() < 0.01,
        "{p:?}"
    );
    sim.clear_log();
    c.preset_store(3).unwrap();
    c.ptz_goto(Pose::default()).unwrap();
    c.preset_recall(3).unwrap();
    assert_eq!(
        sim.targets()[0],
        "GET /axis-cgi/com/ptzconfig.cgi?camera=1&setserverpresetname=se-3"
    );
    assert_eq!(
        sim.targets()[2],
        "GET /axis-cgi/com/ptz.cgi?camera=1&gotoserverpresetname=se-3"
    );
    assert!(
        (c.ptz_position().unwrap().tilt - 0.5).abs() < 0.01,
        "the preset came back"
    );
}

#[test]
fn axis_errors_missing_controls_wrong_password_and_slow_cameras() {
    let sim = started(Vendor::Axis, AuthMode::Digest);
    sim.state.lock().unwrap().missing = vec!["Sharpness".into()];
    let mut c = cam(&sim, "axis", "s3cret");
    let caps = c.capabilities().unwrap();
    assert!(
        !caps.supports(Control::Sharpness) && caps.supports(Control::Contrast),
        "a control this model lacks is hidden"
    );
    assert!(
        matches!(c.set(Control::Sharpness, 5.0), Err(CamError::Rejected(m)) if m.contains("Error"))
    );
    assert!(matches!(
        c.set(Control::Contrast, 101.0),
        Err(CamError::OutOfRange { .. })
    ));
    assert!(matches!(
        c.preset_recall(40),
        Err(CamError::OutOfRange { .. })
    ));
    assert!(matches!(c.preset_recall(9), Err(CamError::Rejected(m)) if m.contains("no preset")));
    // Wrong password: Unauthorized, and it does not loop.
    let mut bad = cam(&sim, "axis", "nope");
    assert_eq!(bad.capabilities().map(|_| ()), Err(CamError::Unauthorized));
    // No credentials at all.
    let mut none = HttpCamera::new(
        Client::new(TcpHttp::default(), None),
        &sim.base(),
        profile("axis"),
    );
    assert_eq!(none.capabilities().map(|_| ()), Err(CamError::Unauthorized));
    // The camera's server errors are refusals, not crashes.
    sim.state.lock().unwrap().status_next = Some(500);
    assert!(
        matches!(c.set(Control::Contrast, 10.0), Err(CamError::Rejected(m)) if m.contains("500"))
    );
    // A camera with no PTZ says so, and ptz calls surface the camera's error text.
    sim.state.lock().unwrap().has_ptz = false;
    let mut c2 = cam(&sim, "axis", "s3cret");
    let caps = c2.capabilities().unwrap();
    assert!(!caps.ptz.pan_tilt && caps.supports(Control::Brightness));
    // Slow camera against a short timeout.
    let mut slow = HttpCamera::new(
        Client::new(
            TcpHttp {
                timeout: Duration::from_millis(300),
            },
            creds("s3cret"),
        ),
        &sim.base(),
        profile("axis"),
    );
    sim.state.lock().unwrap().delay = Duration::from_millis(900);
    assert_eq!(slow.set(Control::Brightness, 5.0), Err(CamError::Timeout));
}

#[test]
fn dahua_cgi_requests_and_directions() {
    let sim = started(Vendor::Dahua, AuthMode::Digest);
    sim.state.lock().unwrap().missing = vec!["Saturation".into()];
    let mut c = cam(&sim, "dahua", "s3cret");
    let caps = c.capabilities().unwrap();
    assert!(
        caps.supports(Control::Brightness)
            && caps.supports(Control::Contrast)
            && !caps.supports(Control::Saturation)
    );
    assert!(
        !caps.supports(Control::Sharpness),
        "the profile does not claim what the brand's CGI lacks"
    );
    sim.clear_log();
    c.set(Control::Contrast, 33.0).unwrap();
    assert_eq!(
        sim.targets(),
        ["GET /cgi-bin/configManager.cgi?action=setConfig&VideoColor[0][0].Contrast=33"]
    );
    assert_eq!(c.get(Control::Contrast).unwrap().value, 33.0);
    sim.clear_log();
    c.ptz_velocity(1.0, 0.0, 0.0).unwrap();
    c.ptz_velocity(-1.0, 1.0, 0.0).unwrap();
    c.ptz_velocity(0.0, -0.5, 0.0).unwrap();
    c.ptz_velocity(0.0, 0.0, 1.0).unwrap();
    assert_eq!(
        sim.targets(),
        [
            "GET /cgi-bin/ptz.cgi?action=start&channel=0&code=Right&arg1=8&arg2=8&arg3=0",
            "GET /cgi-bin/ptz.cgi?action=start&channel=0&code=LeftUp&arg1=8&arg2=8&arg3=0",
            "GET /cgi-bin/ptz.cgi?action=start&channel=0&code=Down&arg1=4&arg2=4&arg3=0",
            "GET /cgi-bin/ptz.cgi?action=start&channel=0&code=ZoomTele&arg1=0&arg2=0&arg3=0"
        ]
    );
    sim.clear_log();
    c.ptz_stop().unwrap();
    assert_eq!(sim.targets().len(), 2, "stop both the move and the zoom");
    assert!(sim.targets()[0].contains("action=stop"));
    sim.clear_log();
    c.preset_store(2).unwrap();
    c.preset_recall(2).unwrap();
    assert_eq!(
        sim.targets(),
        [
            "GET /cgi-bin/ptz.cgi?action=start&channel=0&code=SetPreset&arg1=0&arg2=3&arg3=0",
            "GET /cgi-bin/ptz.cgi?action=start&channel=0&code=GotoPreset&arg1=0&arg2=3&arg3=0"
        ]
    );
    // The camera says "Error" in a 200: that is a refusal.
    assert!(matches!(c.preset_recall(9), Err(CamError::Rejected(_))));
    assert!(
        matches!(c.ptz_goto(Pose::default()), Err(CamError::Unsupported(_))),
        "no absolute move in this CGI"
    );
}

#[test]
fn hikvision_isapi_xml_bodies_and_absolute_moves() {
    let sim = started(Vendor::Hikvision, AuthMode::Digest);
    let mut c = cam(&sim, "hikvision", "s3cret");
    let caps = c.capabilities().unwrap();
    for k in [
        Control::Brightness,
        Control::Contrast,
        Control::Saturation,
        Control::Sharpness,
    ] {
        assert!(caps.supports(k), "{k:?}");
    }
    sim.clear_log();
    c.set(Control::Brightness, 80.0).unwrap();
    let l = &sim.log()[0];
    assert_eq!(
        (l.method.as_str(), l.target.as_str()),
        ("PUT", "/ISAPI/Image/channels/1/color")
    );
    assert_eq!(
        l.body,
        "<Color><brightnessLevel>80</brightnessLevel></Color>"
    );
    assert_eq!(c.get(Control::Brightness).unwrap().value, 80.0);
    c.set(Control::Sharpness, 40.0).unwrap();
    assert_eq!(
        sim.log().last().unwrap().body,
        "<Sharpness><sharpnessLevel>40</sharpnessLevel></Sharpness>"
    );
    sim.clear_log();
    c.ptz_velocity(0.5, 0.0, -1.0).unwrap();
    assert_eq!(
        sim.log()[0].body,
        "<PTZData><pan>50</pan><tilt>0</tilt><zoom>-100</zoom></PTZData>"
    );
    sim.clear_log();
    c.ptz_goto(Pose {
        pan: 0.0,
        tilt: 0.0,
        zoom: 0.5,
    })
    .unwrap();
    assert_eq!(sim.log()[0].body, "<PTZData><AbsoluteHigh><elevation>0</elevation><azimuth>1800</azimuth><absoluteZoom>505</absoluteZoom></AbsoluteHigh></PTZData>");
    let p = c.ptz_position().unwrap();
    assert!(
        p.pan.abs() < 0.01 && p.tilt.abs() < 0.01 && (p.zoom - 0.5).abs() < 0.01,
        "{p:?}"
    );
    sim.clear_log();
    c.preset_store(0).unwrap();
    c.preset_recall(0).unwrap();
    assert_eq!(
        sim.targets(),
        [
            "PUT /ISAPI/PTZCtrl/channels/1/presets/1",
            "PUT /ISAPI/PTZCtrl/channels/1/presets/1/goto"
        ]
    );
    assert!(sim.log()[0].body.contains("<presetName>se-0</presetName>"));
    // The camera refuses (statusCode 3): Rejected with its text.
    assert!(
        matches!(c.preset_recall(7), Err(CamError::Rejected(m)) if m.contains("Invalid Operation"))
    );
}

#[test]
fn reolink_token_sign_in_json_bodies_and_expiry() {
    let sim = started(Vendor::Reolink, AuthMode::None);
    let mut bad = cam(&sim, "reolink", "wrong");
    assert_eq!(bad.capabilities().map(|_| ()), Err(CamError::Unauthorized));
    let mut c = cam(&sim, "reolink", "s3cret");
    let caps = c.capabilities().unwrap();
    assert!(caps.supports(Control::Brightness) && caps.ptz.pan_tilt);
    let log = sim.log();
    let login = log
        .iter()
        .find(|l| l.target.contains("cmd=Login") && l.body.contains("s3cret"))
        .expect("logged in once");
    assert_eq!(login.method, "POST");
    assert!(login.body.contains("\"userName\":\"admin\""));
    sim.clear_log();
    c.set(Control::Brightness, 200.0).unwrap();
    let l = &sim.log()[0];
    assert_eq!(l.target, "/cgi-bin/api.cgi?cmd=SetImage&token=tok-7f3a");
    assert_eq!(l.body, "[{\"cmd\":\"SetImage\",\"action\":0,\"param\":{\"Image\":{\"channel\":0,\"bright\":200}}}]");
    assert_eq!(c.get(Control::Brightness).unwrap().value, 200.0);
    sim.clear_log();
    c.ptz_velocity(-0.5, 0.0, 0.0).unwrap();
    assert_eq!(
        sim.log()[0].body,
        "[{\"cmd\":\"PtzCtrl\",\"param\":{\"channel\":0,\"op\":\"Left\",\"speed\":16}}]"
    );
    c.ptz_stop().unwrap();
    assert!(sim.log()[1].body.contains("\"op\":\"Stop\""));
    c.preset_store(4).unwrap();
    c.preset_recall(4).unwrap();
    assert!(
        sim.log()[2].body.contains("\"id\":4") && sim.log()[2].body.contains("\"name\":\"se-4\"")
    );
    assert!(
        matches!(c.preset_recall(9), Err(CamError::Rejected(m)) if m.contains("preset not found"))
    );
    // The camera forgets the token: the error says so; signing in again recovers.
    sim.state.lock().unwrap().token = "tok-new".into();
    assert!(
        matches!(c.set(Control::Contrast, 10.0), Err(CamError::Rejected(m)) if m.contains("login first"))
    );
    c.forget_login();
    c.set(Control::Contrast, 10.0).unwrap();
    assert_eq!(sim.state.lock().unwrap().values["contrast"], 10.0);
}

#[test]
fn ptzoptics_basic_auth_and_cgi_commands() {
    let sim = started(Vendor::PtzOptics, AuthMode::Basic);
    let mut c = cam(&sim, "ptzoptics", "s3cret");
    let caps = c.capabilities().unwrap();
    assert!(
        caps.controls.is_empty(),
        "image settings go through ONVIF or VISCA for this brand"
    );
    assert!(caps.ptz.pan_tilt && caps.ptz.presets > 0 && !caps.ptz.absolute);
    sim.clear_log();
    c.ptz_velocity(-1.0, 1.0, 0.0).unwrap();
    c.ptz_velocity(0.0, 0.0, -0.5).unwrap();
    assert_eq!(
        sim.targets(),
        [
            "GET /cgi-bin/ptzctrl.cgi?ptzcmd&leftup&18&18",
            "GET /cgi-bin/ptzctrl.cgi?ptzcmd&zoomout&9"
        ]
    );
    let l = sim.log();
    assert!(
        l[0].authorization.is_none() && !l[0].authed,
        "the first request meets the challenge"
    );
    assert!(
        l.last()
            .unwrap()
            .authorization
            .as_deref()
            .unwrap()
            .starts_with("Basic "),
        "then Basic goes out with the request"
    );
    sim.clear_log();
    c.ptz_stop().unwrap();
    assert_eq!(
        sim.targets(),
        [
            "GET /cgi-bin/ptzctrl.cgi?ptzcmd&ptzstop",
            "GET /cgi-bin/ptzctrl.cgi?ptzcmd&zoomstop"
        ]
    );
    c.preset_store(5).unwrap();
    c.preset_recall(5).unwrap();
    assert_eq!(
        sim.targets()[2..],
        [
            "GET /cgi-bin/ptzctrl.cgi?ptzcmd&posset&5",
            "GET /cgi-bin/ptzctrl.cgi?ptzcmd&poscall&5"
        ]
    );
    assert_eq!(
        cam(&sim, "ptzoptics", "bad").ptz_stop(),
        Err(CamError::Unauthorized)
    );
}

#[test]
fn the_brand_is_recognised_from_the_camera_itself() {
    let profiles = builtin();
    for (v, auth, want) in [
        (Vendor::Axis, AuthMode::Digest, "axis"),
        (Vendor::Dahua, AuthMode::Digest, "dahua"),
        (Vendor::Hikvision, AuthMode::Digest, "hikvision"),
        (Vendor::Reolink, AuthMode::None, "reolink"),
        (Vendor::PtzOptics, AuthMode::Basic, "ptzoptics"),
    ] {
        let sim = started(v, auth);
        let mut client = Client::new(TcpHttp::default(), creds("s3cret"));
        let found = detect(&mut client, &sim.base(), &profiles).unwrap();
        assert_eq!(found.map(|p| p.id), Some(want.to_string()), "{want}");
    }
    // Nothing recognisable: None, not an error. Wrong sign-in is an error.
    let sim = started(Vendor::Axis, AuthMode::Digest);
    let mut client = Client::new(TcpHttp::default(), creds("nope"));
    assert_eq!(
        detect(&mut client, &sim.base(), &profiles),
        Err(CamError::Unauthorized)
    );
    let mut client = Client::new(TcpHttp::default(), creds("s3cret"));
    assert_eq!(
        detect(&mut client, &sim.base(), &profiles[3..4]).unwrap(),
        None
    );
}

#[test]
fn the_dashboard_panel_says_whether_it_can_be_embedded() {
    let sim = started(Vendor::Axis, AuthMode::Digest);
    let mut client = Client::new(TcpHttp::default(), creds("s3cret"));
    let p = dashboard_panel(&mut client, &sim.base(), "/", "Axis", Some("cam-17"));
    assert_eq!(p.url, format!("{}/", sim.base()));
    assert_eq!(p.embeddable, Some(true));
    assert_eq!(
        p.credential_account.as_deref(),
        Some("cam-17"),
        "an account name, never the secret"
    );
    assert!(!serde_json::to_string(&p).unwrap().contains("s3cret"));
    sim.state.lock().unwrap().frame_headers = vec![("X-Frame-Options".into(), "DENY".into())];
    assert_eq!(
        dashboard_panel(&mut client, &sim.base(), "/", "Axis", None).embeddable,
        Some(false)
    );
    sim.state.lock().unwrap().frame_headers = vec![(
        "Content-Security-Policy".into(),
        "frame-ancestors 'self'".into(),
    )];
    assert_eq!(
        dashboard_panel(&mut client, &sim.base(), "/", "Axis", None).embeddable,
        Some(false)
    );
    // Unreachable: unknown, and the UI opens it externally.
    drop(sim);
    let mut quick = Client::new(
        TcpHttp {
            timeout: Duration::from_millis(200),
        },
        None,
    );
    assert_eq!(
        dashboard_panel(&mut quick, "http://127.0.0.1:9", "/", "x", None).embeddable,
        None
    );
    assert_eq!(
        HttpCamera::new(
            Client::new(TcpHttp::default(), None),
            "http://10.0.0.5/",
            profile("hikvision")
        )
        .dashboard_url(),
        "http://10.0.0.5/"
    );
}

#[test]
fn http_replies_parse_chunks_and_headers() {
    let r = parse_response(b"HTTP/1.1 200 OK\r\nX-Frame-Options: DENY\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n0\r\n\r\n").unwrap();
    assert_eq!(
        (r.status, r.body.as_str(), r.header("x-frame-options")),
        (200, "abc", Some("DENY"))
    );
    assert!(parse_response(b"nonsense").is_err());
    assert!(parse_response(b"HTTP/1.1 x\r\n\r\n").is_err());
}
