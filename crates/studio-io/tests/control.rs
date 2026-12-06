//! Studio's real switcher and mixer, driven through the phone remote, MIDI and the composite
//! surface, end to end.
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use studio_core::ui::Surface;
use studio_io::midi::*;
use studio_io::surface::SurfaceController;

mod support {
    include!("control_support.rs");
}
use support::controller;

fn option_value(ctl: &SurfaceController, id: &str) -> f64 {
    ctl.state()
        .options
        .iter()
        .find(|o| o.id == id)
        .unwrap()
        .value
        .as_f64()
        .unwrap()
}

#[test]
fn the_composite_exposes_cues_switcher_standby_and_mixer_faders_together() {
    let (ctl, _) = controller();
    let s = ctl.state();
    let ids: Vec<&str> = s.controls.iter().map(|c| c.id.as_str()).collect();
    for want in [
        "preview:wide",
        "take",
        "cut",
        "go",
        "back",
        "standby",
        "record",
        "mute:podium",
        "mutebus:main",
    ] {
        assert!(ids.contains(&want), "missing {want} in {ids:?}");
    }
    assert!(
        s.options.iter().any(|o| o.id == "gain:podium")
            && s.options.iter().any(|o| o.id == "transition")
    );
    assert_eq!(s.title, "Test");
}

#[test]
fn presses_and_options_reach_the_right_part() {
    let (ctl, _) = controller();
    ctl.press("preview:speaker", None).unwrap();
    ctl.press("cut", None).unwrap();
    assert!(
        ctl.state().status.contains("SPEAKER"),
        "{}",
        ctl.state().status
    );
    ctl.press("standby", None).unwrap();
    assert_eq!(ctl.state().status, "On standby");
    ctl.press("mute:podium", None).unwrap();
    assert!(
        ctl.state()
            .controls
            .iter()
            .find(|c| c.id == "mute:podium")
            .unwrap()
            .active
    );
    ctl.set_option("gain:podium", &json!(-6.0)).unwrap();
    assert_eq!(option_value(&ctl, "gain:podium"), -6.0);
    ctl.set_option("duration_ms", &json!(800)).unwrap();
    assert_eq!(option_value(&ctl, "duration_ms"), 800.0);
    assert!(ctl
        .press("nonsense", None)
        .unwrap_err()
        .contains("nonsense"));
    // A refusal from the engine is shown as it is, not swallowed as "unknown".
    assert!(ctl
        .set_option("gain:podium", &json!(99.0))
        .unwrap_err()
        .contains("must be"));
}

#[test]
fn midi_pads_and_faders_drive_the_show() {
    let (ctl, _) = controller();
    let map = MidiMap {
        bindings: vec![
            Binding {
                on: Trigger::Note {
                    note: 36,
                    channel: Some(1),
                },
                then: Action::Press {
                    id: "preview:wide".into(),
                    arg: None,
                },
            },
            Binding {
                on: Trigger::Note {
                    note: 37,
                    channel: None,
                },
                then: Action::Press {
                    id: "preview:speaker".into(),
                    arg: None,
                },
            },
            Binding {
                on: Trigger::Note {
                    note: 38,
                    channel: None,
                },
                then: Action::Press {
                    id: "cut".into(),
                    arg: None,
                },
            },
            Binding {
                on: Trigger::Program {
                    program: 5,
                    channel: None,
                },
                then: Action::Press {
                    id: "standby".into(),
                    arg: None,
                },
            },
            Binding {
                on: Trigger::Cc {
                    cc: 7,
                    channel: Some(1),
                },
                then: Action::Option {
                    id: "gain:podium".into(),
                    min: -60.0,
                    max: 12.0,
                },
            },
            Binding {
                on: Trigger::Cc {
                    cc: 64,
                    channel: None,
                },
                then: Action::Press {
                    id: "mute:podium".into(),
                    arg: None,
                },
            },
        ],
    };
    // The mapping survives a round trip through the JSON the user edits.
    assert_eq!(MidiMap::from_json(&map.to_json()).unwrap(), map);
    let mut port = FakeMidiPort::default();
    let router = attach(&mut port, MidiRouter::new(map, ctl.clone())).unwrap();

    port.send(&[0x90, 37, 100]); // pads: note 37 on any channel previews SPEAKER
    port.send(&[0x90, 38, 100]); // cut
    assert!(
        ctl.state().status.contains("SPEAKER"),
        "{}",
        ctl.state().status
    );
    // Note-on with velocity 0 is a note-off and does nothing; a wrong channel does nothing.
    port.send(&[0x90, 36, 0]);
    port.send(&[0x91, 36, 100]);
    assert!(ctl.state().status.contains("SPEAKER"));
    port.send(&[0x90, 36, 100]);
    port.send(&[0x90, 38, 100]);
    assert!(ctl.state().status.contains("WIDE"));

    // A fader: 0 is the bottom of the range, 127 the top, in between is scaled.
    port.send(&[0xB0, 7, 0]);
    assert_eq!(option_value(&ctl, "gain:podium"), -60.0);
    port.send(&[0xB0, 7, 127]);
    assert_eq!(option_value(&ctl, "gain:podium"), 12.0);
    port.send(&[0xB0, 7, 64]);
    assert!((option_value(&ctl, "gain:podium") - (-60.0 + 72.0 * 64.0 / 127.0)).abs() < 1e-4);

    // A sustain-style pedal press-and-release presses once: only the rising edge counts.
    port.send(&[0xB0, 64, 127]);
    port.send(&[0xB0, 64, 127]);
    port.send(&[0xB0, 64, 0]);
    assert!(
        ctl.state()
            .controls
            .iter()
            .find(|c| c.id == "mute:podium")
            .unwrap()
            .active
    );
    port.send(&[0xB0, 64, 127]);
    assert!(
        !ctl.state()
            .controls
            .iter()
            .find(|c| c.id == "mute:podium")
            .unwrap()
            .active
    );

    port.send(&[0xC0, 5]); // program change 5: standby
    assert_eq!(ctl.state().status, "On standby");

    // System messages, garbage and truncated messages are ignored.
    for junk in [
        &[0xF8][..],
        &[0xF0, 1, 2, 0xF7],
        &[],
        &[0x90],
        &[0x90, 200, 1],
        &[0x50, 1, 2],
    ] {
        port.send(junk);
    }
    assert_eq!(ctl.state().status, "On standby");
    // The monitor line shows a failure in words.
    router
        .lock()
        .unwrap()
        .on_message(MidiMsg::Program { ch: 0, program: 9 });
    assert_eq!(router.lock().unwrap().last_result, None);
}

#[test]
fn parse_reads_the_message_kinds() {
    assert_eq!(
        parse(&[0x93, 60, 90]),
        Some(MidiMsg::NoteOn {
            ch: 3,
            note: 60,
            vel: 90
        })
    );
    assert_eq!(
        parse(&[0x93, 60, 0]),
        Some(MidiMsg::NoteOff { ch: 3, note: 60 })
    );
    assert_eq!(
        parse(&[0x80, 60, 10]),
        Some(MidiMsg::NoteOff { ch: 0, note: 60 })
    );
    assert_eq!(
        parse(&[0xBF, 1, 2]),
        Some(MidiMsg::Cc {
            ch: 15,
            cc: 1,
            value: 2
        })
    );
    assert_eq!(
        parse(&[0xC2, 9]),
        Some(MidiMsg::Program { ch: 2, program: 9 })
    );
    assert_eq!(parse(&[0xE0, 1, 2]), None);
}

/// The body of a chunked HTTP/1.1 response: hex size, CRLF, that many bytes, CRLF, ... 0.
fn dechunk(raw: &str) -> String {
    let mut out = String::new();
    let mut rest = raw;
    while let Some((size, tail)) = rest.split_once("\r\n") {
        let n =
            usize::from_str_radix(size.split(';').next().unwrap_or("0").trim(), 16).unwrap_or(0);
        if n == 0 || tail.len() < n {
            break;
        }
        out.push_str(&tail[..n]);
        rest = tail[n..].trim_start_matches("\r\n");
    }
    out
}

fn post(port: u16, token: &str, path: &str, body: &str) -> (u16, Value) {
    let req = format!("POST {path} HTTP/1.1\r\nHost: x\r\nCookie: snapeye_remote={token}\r\nX-SnapEye: 1\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.write_all(req.as_bytes()).unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    let (head, body) = out.split_once("\r\n\r\n").unwrap();
    // A large state is sent chunked (the server does not know its length up front).
    let body = if head.to_lowercase().contains("transfer-encoding: chunked") {
        dechunk(body)
    } else {
        body.to_string()
    };
    (
        head.split_whitespace().nth(1).unwrap().parse().unwrap(),
        serde_json::from_str(&body).unwrap_or(Value::Null),
    )
}

#[test]
fn the_phone_remote_runs_the_show_including_arguments_and_faders() {
    let (ctl, _) = controller();
    let token = snapeye_remote::new_token();
    let remote = snapeye_remote::Remote::start_on(
        SocketAddr::from(([127, 0, 0, 1], 0)),
        &token,
        Arc::new(ctl.clone()),
    )
    .unwrap();
    let p = remote.port();
    // The plain press endpoint (what the existing page uses).
    assert_eq!(
        post(p, &token, "/api/press", r#"{"id":"preview:speaker"}"#).0,
        200
    );
    // The Studio endpoint: protocol requests with arguments and options.
    let (c, v) = post(p, &token, "/api/studio", r#"{"op":"press","id":"cut"}"#);
    assert_eq!(c, 200);
    assert!(v["state"]["status"].as_str().unwrap().contains("SPEAKER"));
    let (c, v) = post(
        p,
        &token,
        "/api/studio",
        r#"{"op":"set_option","id":"gain:podium","value":-12}"#,
    );
    assert_eq!(c, 200);
    assert_eq!(option_value(&ctl, "gain:podium"), -12.0);
    assert!(v["state"]["controls"].is_array());
    let (c, v) = post(
        p,
        &token,
        "/api/studio",
        r#"{"op":"set_option","id":"gain:podium","value":500}"#,
    );
    assert_eq!(c, 422);
    assert!(v["error"].as_str().unwrap().contains("must be"));
    assert_eq!(
        post(p, &token, "/api/studio", r#"{"op":"press","id":"standby"}"#).0,
        200
    );
    assert_eq!(ctl.state().status, "On standby");
}

#[test]
fn state_view_is_what_the_page_reads() {
    let (ctl, surface) = controller();
    let v = serde_json::to_value(surface.lock().unwrap().state()).unwrap();
    assert!(v["controls"][0]["id"].is_string() && v["options"].is_array());
    let via_controller = snapeye_remote::Controller::state(&ctl);
    assert_eq!(via_controller, v);
}
