//! Control inputs routed to the presentation engine.
use serde_json::json;
use std::sync::{Arc, Mutex};
use studio_io::midi::*;
use studio_io::slides::*;
use studio_io::streamdeck::*;

mod support {
    include!("control_support.rs");
}

#[test]
fn midi_notes_stream_deck_keys_and_remote_commands_reach_the_engine() {
    let (ctl, _) = support::controller();
    let sink = RecordingSink::default();
    let (triggers, actions) = (sink.triggers.clone(), sink.actions.clone());
    let h = hub(sink);
    let ctl = ctl.with_slides(h.clone());

    // MIDI: every note-on goes to the engine (channel counted from 1); other messages do not;
    // the show's own MIDI bindings still run.
    let map = MidiMap {
        bindings: vec![Binding {
            on: Trigger::Note {
                note: 38,
                channel: None,
            },
            then: Action::Press {
                id: "cut".into(),
                arg: None,
            },
        }],
    };
    let mut port = FakeMidiPort::default();
    attach(
        &mut port,
        MidiRouter::new(map, ctl.clone()).with_slides(h.clone()),
    )
    .unwrap();
    port.send(&[0x90, 36, 100]); // note on, channel 1
    port.send(&[0x93, 40, 90]); // channel 4
    port.send(&[0x90, 36, 0]); // note-off in disguise
    port.send(&[0xB0, 7, 100]); // a fader
    assert_eq!(
        *triggers.lock().unwrap(),
        vec![
            SlideTrigger::Midi {
                channel: 1,
                note: 36
            },
            SlideTrigger::Midi {
                channel: 4,
                note: 40
            }
        ]
    );

    // Stream Deck: keys bound to a Studio control run it; free keys go to the engine.
    let model = MODELS[0];
    let fake = Arc::new(Mutex::new(FakeDeck::default()));
    let mut deck = Deck::new(
        Box::new(fake.clone()),
        model,
        vec![Some("standby".into())],
        ctl.clone(),
        50,
    )
    .unwrap()
    .with_slides(h);
    fake.lock()
        .unwrap()
        .inputs
        .push_back(input_report(&model, &[0]));
    fake.lock()
        .unwrap()
        .inputs
        .push_back(input_report(&model, &[]));
    fake.lock()
        .unwrap()
        .inputs
        .push_back(input_report(&model, &[7]));
    for _ in 0..3 {
        assert!(deck.poll(10).unwrap().is_empty());
    }
    assert_eq!(
        ctl.state().status,
        "On standby",
        "key 0 ran its bound control"
    );
    assert_eq!(
        triggers.lock().unwrap().last(),
        Some(&SlideTrigger::StreamDeck { key: 7 })
    );
    assert_eq!(
        triggers.lock().unwrap().len(),
        3,
        "key 0 was not also sent to the presentation"
    );

    // The remote: a command, and an action carried as JSON.
    let r = ctl.request(&json!({"op": "slides_remote", "command": "next"}));
    assert_eq!(r["ok"], true);
    assert_eq!(
        triggers.lock().unwrap().last(),
        Some(&SlideTrigger::Remote {
            command: "next".into()
        })
    );
    let act = json!({"GotoSlide": {"index": 3}});
    let r = ctl.request(&json!({"op": "slides", "action": act}));
    assert_eq!(
        (r["ok"].clone(), r["result"]["ran"].clone()),
        (json!(true), act.clone())
    );
    assert_eq!(*actions.lock().unwrap(), vec![act]);
    assert!(
        r["state"]["controls"].is_array(),
        "the reply still carries Studio's state"
    );
    // Mistakes are answered in words.
    assert_eq!(ctl.request(&json!({"op": "slides"}))["ok"], false);
    assert_eq!(
        ctl.request(&json!({"op": "slides", "action": {"bogus": 1}}))["error"],
        "that is not a slide action"
    );
    assert_eq!(ctl.request(&json!({"op": "slides_remote"}))["ok"], false);
    // Existing requests are unaffected.
    assert_eq!(ctl.request(&json!({"op": "state"}))["ok"], true);
}

#[test]
fn without_a_presentation_open_everything_is_quietly_ignored_or_explained() {
    let (ctl, _) = support::controller();
    let r = ctl.request(&json!({"op": "slides", "action": {"x": 1}}));
    assert_eq!(
        (r["ok"].clone(), r["error"].clone()),
        (json!(false), json!("no presentation is open"))
    );
    assert!(ctl
        .slide_trigger(SlideTrigger::Remote {
            command: "next".into()
        })
        .is_ok());
}

#[test]
fn the_remote_server_carries_slides_requests() {
    use std::io::{Read, Write};
    let (ctl, _) = support::controller();
    let ctl = ctl.with_slides(hub(RecordingSink::default()));
    let token = snapeye_remote::new_token();
    let remote = snapeye_remote::Remote::start_on(
        std::net::SocketAddr::from(([127, 0, 0, 1], 0)),
        &token,
        Arc::new(ctl),
    )
    .unwrap();
    let body = r#"{"op":"slides","action":{"NextSlide":null}}"#;
    let req = format!("POST /api/studio HTTP/1.1\r\nHost: x\r\nCookie: snapeye_remote={token}\r\nX-SnapEye: 1\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    let mut s = std::net::TcpStream::connect(("127.0.0.1", remote.port())).unwrap();
    s.write_all(req.as_bytes()).unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    assert!(out.starts_with("HTTP/1.1 200"), "{out}");
    assert!(out.contains("\"ran\""), "{out}");
}
