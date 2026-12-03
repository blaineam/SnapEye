//! VISCA against a simulated camera: exact bytes, replies, errors, timeouts, capability discovery,
//! and the real UDP transport end to end.

use std::time::Duration;

use studio_camera::control::*;
use studio_camera::visca::sim::{shared, SimCamera, SimTransport, UdpServer};
use studio_camera::visca::*;

fn cam() -> (ViscaCamera<SimTransport>, studio_camera::visca::sim::Shared) {
    let sim = shared();
    let mut c = ViscaCamera::new(SimTransport::new(sim.clone()));
    c.timeouts = Timeouts {
        ack: Duration::from_millis(30),
        completion: Duration::from_millis(60),
        retries: 2,
    };
    (c, sim)
}

fn sent(sim: &studio_camera::visca::sim::Shared) -> Vec<Vec<u8>> {
    sim.lock().unwrap().received.clone()
}

#[test]
fn command_bytes_are_exact() {
    let l = Limits::default();
    assert_eq!(
        pan_tilt_drive(1, 1.0, 0.5, &l),
        [0x81, 0x01, 0x06, 0x01, 0x18, 0x0A, 0x02, 0x01, 0xFF]
    );
    assert_eq!(
        pan_tilt_drive(1, -1.0, -1.0, &l),
        [0x81, 0x01, 0x06, 0x01, 0x18, 0x14, 0x01, 0x02, 0xFF]
    );
    assert_eq!(
        pan_tilt_drive(1, 0.0, 0.0, &l),
        [0x81, 0x01, 0x06, 0x01, 0x01, 0x01, 0x03, 0x03, 0xFF]
    );
    assert_eq!(pan_tilt_drive(3, 0.0, 1.0, &l)[0], 0x83);
    // -2448 = 0xF670, 100 = 0x0064
    assert_eq!(
        pan_tilt_absolute(1, -2448, 100, (0x18, 0x14)),
        [
            0x81, 0x01, 0x06, 0x02, 0x18, 0x14, 0x0F, 0x06, 0x07, 0x00, 0x00, 0x00, 0x06, 0x04,
            0xFF
        ]
    );
    assert_eq!(zoom_drive(1, 1.0), [0x81, 0x01, 0x04, 0x07, 0x27, 0xFF]);
    assert_eq!(zoom_drive(1, -0.5), [0x81, 0x01, 0x04, 0x07, 0x34, 0xFF]);
    assert_eq!(zoom_drive(1, 0.0), [0x81, 0x01, 0x04, 0x07, 0x00, 0xFF]);
    assert_eq!(
        zoom_direct(1, 0x4000),
        [0x81, 0x01, 0x04, 0x47, 0x04, 0x00, 0x00, 0x00, 0xFF]
    );
    assert_eq!(
        focus_direct(1, 0x1234),
        [0x81, 0x01, 0x04, 0x48, 0x01, 0x02, 0x03, 0x04, 0xFF]
    );
    assert_eq!(focus_auto(1, true), [0x81, 0x01, 0x04, 0x38, 0x02, 0xFF]);
    assert_eq!(focus_auto(1, false), [0x81, 0x01, 0x04, 0x38, 0x03, 0xFF]);
    assert_eq!(
        preset(1, PresetAction::Recall, 5),
        [0x81, 0x01, 0x04, 0x3F, 0x02, 0x05, 0xFF]
    );
    assert_eq!(
        preset(1, PresetAction::Set, 0),
        [0x81, 0x01, 0x04, 0x3F, 0x01, 0x00, 0xFF]
    );
    assert_eq!(
        wb_mode(1, WbMode::Manual),
        [0x81, 0x01, 0x04, 0x35, 0x05, 0xFF]
    );
    assert_eq!(
        wb_gain(1, false, 0xA5),
        [0x81, 0x01, 0x04, 0x43, 0x00, 0x00, 0x0A, 0x05, 0xFF]
    );
    assert_eq!(
        wb_gain(1, true, 0x10),
        [0x81, 0x01, 0x04, 0x44, 0x00, 0x00, 0x01, 0x00, 0xFF]
    );
    assert_eq!(
        ae_mode(1, AeMode::Manual),
        [0x81, 0x01, 0x04, 0x39, 0x03, 0xFF]
    );
    assert_eq!(
        ae_direct(1, AeValue::Iris, 0x11),
        [0x81, 0x01, 0x04, 0x4B, 0x00, 0x00, 0x01, 0x01, 0xFF]
    );
    assert_eq!(inquiry(1, &INQ_ZOOM_POS), [0x81, 0x09, 0x04, 0x47, 0xFF]);
    assert_eq!(
        inquiry(1, &INQ_PAN_TILT_POS),
        [0x81, 0x09, 0x06, 0x12, 0xFF]
    );
}

#[test]
fn replies_are_parsed_and_junk_is_refused() {
    assert_eq!(
        parse_reply(&[0x90, 0x41, 0xFF]).unwrap(),
        Reply::Ack { socket: 1 }
    );
    assert_eq!(
        parse_reply(&[0x90, 0x52, 0xFF]).unwrap(),
        Reply::Completion { socket: 2 }
    );
    assert_eq!(
        parse_reply(&[0x90, 0x50, 0x04, 0x00, 0x00, 0x00, 0xFF]).unwrap(),
        Reply::Answer(vec![4, 0, 0, 0])
    );
    assert_eq!(
        parse_reply(&[0x90, 0x61, 0x41, 0xFF]).unwrap(),
        Reply::Error {
            socket: 1,
            code: 0x41
        }
    );
    assert!(matches!(
        parse_reply(&[0x88, 0x30, 0x02, 0xFF]).unwrap(),
        Reply::Other(_)
    ));
    assert!(parse_reply(&[]).is_err());
    assert!(parse_reply(&[0x90, 0x41]).is_err(), "no terminator");
    assert!(parse_reply(&[0x10, 0x41, 0xFF]).is_err(), "no high bit");
    assert!(parse_reply(&[0x90, 0x70, 0xFF]).is_err(), "unknown kind");
}

#[test]
fn ip_framing_round_trips() {
    let msg = zoom_direct(1, 0x1000);
    let f = ip_frame(&msg, 7);
    assert_eq!(&f[..8], &[0x01, 0x00, 0x00, 0x09, 0x00, 0x00, 0x00, 0x07]);
    let (ty, seq, payload) = ip_unframe(&f).unwrap();
    assert_eq!((ty, seq, payload), (0x0100, 7, &msg[..]));
    // Inquiries use payload type 0110.
    assert_eq!(&ip_frame(&inquiry(1, &INQ_ZOOM_POS), 1)[..2], &[0x01, 0x10]);
    assert!(ip_unframe(&f[..5]).is_err());
    assert!(ip_unframe(&f[..10]).is_err(), "length lies");
}

#[test]
fn setting_controls_sends_the_right_bytes_and_changes_the_camera() {
    let (mut c, sim) = cam();
    c.capabilities().unwrap();
    sim.lock().unwrap().received.clear();
    c.set(Control::Zoom, 8192.0).unwrap();
    assert_eq!(sent(&sim), vec![zoom_direct(1, 8192)]);
    assert_eq!(sim.lock().unwrap().zoom, 8192);
    sim.lock().unwrap().received.clear();
    c.set(Control::Focus, 0x2000 as f32).unwrap();
    assert_eq!(
        sent(&sim),
        vec![focus_auto(1, false), focus_direct(1, 0x2000)],
        "manual focus turns auto off first"
    );
    assert!(!sim.lock().unwrap().focus_auto);
    sim.lock().unwrap().received.clear();
    c.set(Control::WbRedGain, 150.0).unwrap();
    c.set(Control::WbBlueGain, 90.0).unwrap();
    assert_eq!(
        sent(&sim),
        vec![
            wb_mode(1, WbMode::Manual),
            wb_gain(1, false, 150),
            wb_mode(1, WbMode::Manual),
            wb_gain(1, true, 90)
        ]
    );
    {
        let s = sim.lock().unwrap();
        assert_eq!((s.r_gain, s.b_gain), (150, 90));
    }
    c.set_auto(Control::WbRedGain, true).unwrap();
    assert_eq!(sim.lock().unwrap().wb_mode, 0);
    c.set(Control::Iris, 6.0).unwrap();
    assert_eq!(sim.lock().unwrap().ae_mode, 0x03);
    assert_eq!(sim.lock().unwrap().iris, 6);
    c.set_auto(Control::Iris, true).unwrap();
    assert_eq!(sim.lock().unwrap().ae_mode, 0x00);
    // Reading back.
    assert_eq!(c.get(Control::Zoom).unwrap().value, 8192.0);
    let r = c.get(Control::WbRedGain).unwrap();
    assert_eq!((r.value, r.auto), (150.0, true));
    let f = c.get(Control::Focus).unwrap();
    assert!(!f.auto && f.value == 8192.0);
    assert!(matches!(
        c.set(Control::Zoom, 99999.0),
        Err(CamError::OutOfRange { .. })
    ));
    assert!(matches!(
        c.set(Control::Contrast, 1.0),
        Err(CamError::Unsupported(_))
    ));
}

#[test]
fn pan_tilt_zoom_presets_and_position() {
    let (mut c, sim) = cam();
    c.ptz_goto(Pose {
        pan: 0.5,
        tilt: -0.5,
        zoom: 0.25,
    })
    .unwrap();
    {
        let s = sim.lock().unwrap();
        assert_eq!((s.pan, s.tilt, s.zoom), (1224, -648, 4096));
    }
    let p = c.ptz_position().unwrap();
    assert!(
        (p.pan - 0.5).abs() < 1e-3 && (p.tilt + 0.5).abs() < 1e-3 && (p.zoom - 0.25).abs() < 1e-3,
        "{p:?}"
    );
    c.preset_store(3).unwrap();
    c.ptz_goto(Pose::default()).unwrap();
    assert_eq!(sim.lock().unwrap().pan, 0);
    c.preset_recall(3).unwrap();
    assert_eq!(sim.lock().unwrap().pan, 1224);
    assert!(matches!(
        c.preset_recall(200),
        Err(CamError::OutOfRange { .. })
    ));
    // Speed moves.
    sim.lock().unwrap().received.clear();
    c.ptz_velocity(1.0, 0.0, 0.0).unwrap();
    assert_eq!(
        sent(&sim)[0],
        [0x81, 0x01, 0x06, 0x01, 0x18, 0x01, 0x02, 0x03, 0xFF]
    );
    sim.lock().unwrap().pan = 0;
    sim.lock().unwrap().advance(1.0);
    assert!(sim.lock().unwrap().pan > 400, "moves right");
    c.ptz_stop().unwrap();
    let before = sim.lock().unwrap().pan;
    sim.lock().unwrap().advance(1.0);
    assert_eq!(sim.lock().unwrap().pan, before, "stopped");
    assert_eq!(
        sent(&sim).last().unwrap(),
        &vec![0x81, 0x01, 0x04, 0x07, 0x00, 0xFF],
        "stop also stops the zoom"
    );
}

#[test]
fn errors_busy_timeouts_and_missing_acks() {
    let (mut c, sim) = cam();
    c.capabilities().unwrap();
    // Not executable now.
    sim.lock().unwrap().faults.error_next = Some(0x41);
    match c.set(Control::Zoom, 100.0) {
        Err(CamError::Rejected(m)) => assert!(m.contains("cannot do that right now"), "{m}"),
        other => panic!("{other:?}"),
    }
    // A command the camera does not know.
    sim.lock().unwrap().faults.error_next = Some(0x02);
    assert!(matches!(
        c.set(Control::Zoom, 100.0),
        Err(CamError::Rejected(_))
    ));
    // Buffer full twice, then fine: sent three times.
    sim.lock().unwrap().faults.busy = 2;
    sim.lock().unwrap().received.clear();
    c.set(Control::Zoom, 200.0).unwrap();
    assert_eq!(sent(&sim).len(), 3);
    // Always busy: gives up with Busy.
    sim.lock().unwrap().faults.busy = 99;
    assert_eq!(c.set(Control::Zoom, 300.0), Err(CamError::Busy));
    sim.lock().unwrap().faults.busy = 0;
    // The ACK got lost but the command ran: the completion is enough.
    sim.lock().unwrap().faults.drop_ack = 1;
    c.set(Control::Zoom, 400.0).unwrap();
    assert_eq!(sim.lock().unwrap().zoom, 400);
    // ACK but never completes.
    sim.lock().unwrap().faults.never_complete = true;
    assert_eq!(c.set(Control::Zoom, 500.0), Err(CamError::Timeout));
    sim.lock().unwrap().faults.never_complete = false;
    // Silence: retried (3 sends) then Timeout.
    sim.lock().unwrap().faults.silent = true;
    sim.lock().unwrap().received.clear();
    assert_eq!(c.set(Control::Zoom, 600.0), Err(CamError::Timeout));
    assert_eq!(sent(&sim).len(), 3);
    assert_eq!(c.ptz_position(), Err(CamError::Timeout));
}

#[test]
fn capability_discovery_hides_what_the_camera_lacks() {
    // A zoom-only box camera: no pan/tilt, no focus, no white balance gains.
    let sim = shared();
    {
        let mut s = sim.lock().unwrap();
        for q in [
            &[0x06u8, 0x12][..],
            &[0x04, 0x48],
            &[0x04, 0x35],
            &[0x04, 0x43],
            &[0x04, 0x44],
        ] {
            s.unsupported.insert(q.to_vec());
        }
    }
    let mut c = ViscaCamera::new(SimTransport::new(sim.clone()));
    c.timeouts = Timeouts {
        ack: Duration::from_millis(30),
        completion: Duration::from_millis(60),
        retries: 0,
    };
    let caps = c.capabilities().unwrap();
    assert!(caps.ptz.zoom && !caps.ptz.pan_tilt);
    assert!(
        caps.supports(Control::Zoom)
            && !caps.supports(Control::Focus)
            && !caps.supports(Control::WbRedGain)
    );
    assert!(caps.supports(Control::Iris) && caps.has_auto(Control::Iris));
    assert_eq!(caps.range(Control::Iris).unwrap().max, 17.0);
    sim.lock().unwrap().received.clear();
    c.ptz_goto(Pose {
        pan: 1.0,
        tilt: 1.0,
        zoom: 1.0,
    })
    .unwrap();
    let r = sent(&sim);
    assert_eq!(r.len(), 1, "only the zoom command goes out: {r:?}");
    assert_eq!(r[0], zoom_direct(1, 0x4000));
    assert!(matches!(
        c.set(Control::Focus, 1.0),
        Err(CamError::Unsupported(_))
    ));
    // A dead camera is an error, not an empty capability list.
    let (mut c2, sim2) = cam();
    sim2.lock().unwrap().faults.silent = true;
    assert_eq!(c2.capabilities().map(|_| ()), Err(CamError::Timeout));
}

#[test]
fn addresses_other_than_one_are_used() {
    let sim = shared();
    sim.lock().unwrap().addr = 3;
    let mut c = ViscaCamera::new(SimTransport::new(sim.clone())).with_address(3);
    c.set(Control::Zoom, 10.0).unwrap();
    assert_eq!(sim.lock().unwrap().received.last().unwrap()[0], 0x83);
    assert_eq!(sim.lock().unwrap().zoom, 10);
}

#[test]
fn udp_end_to_end_with_headers_and_sequence_numbers() {
    let sim = shared();
    let server = UdpServer::start(sim.clone());
    let mut c = ViscaCamera::new(UdpTransport::connect("127.0.0.1", server.port).unwrap());
    c.timeouts = Timeouts {
        ack: Duration::from_millis(500),
        completion: Duration::from_millis(1000),
        retries: 1,
    };
    c.ptz_goto(Pose {
        pan: -1.0,
        tilt: 1.0,
        zoom: 1.0,
    })
    .unwrap();
    {
        let s = sim.lock().unwrap();
        assert_eq!((s.pan, s.tilt, s.zoom), (-2448, 1296, 0x4000));
    }
    let d = server.datagrams.lock().unwrap().clone();
    assert!(d.len() >= 4, "inquiries then commands: {}", d.len());
    // Sequence numbers count up by one per datagram; commands are type 0100, inquiries 0110.
    let seqs: Vec<u32> = d
        .iter()
        .map(|x| u32::from_be_bytes([x[4], x[5], x[6], x[7]]))
        .collect();
    assert!(seqs.windows(2).all(|w| w[1] == w[0] + 1), "{seqs:?}");
    assert_eq!(&d[0][..2], &[0x01, 0x10]);
    assert_eq!(&d.last().unwrap()[..2], &[0x01, 0x00]);
    // Nothing listening: Timeout, not a hang.
    let dead = UdpTransport::connect("127.0.0.1", 9).unwrap();
    let mut c2 = ViscaCamera::new(dead);
    c2.timeouts = Timeouts {
        ack: Duration::from_millis(30),
        completion: Duration::from_millis(30),
        retries: 0,
    };
    assert!(c2.capabilities().is_err());
}

#[test]
fn smooth_moves_through_visca_are_monotone_and_land_exactly() {
    use studio_camera::motion::*;
    let (mut c, sim) = cam();
    let mv = SmoothMove::plan(
        Pose::default(),
        Pose {
            pan: 0.8,
            tilt: -0.4,
            zoom: 0.6,
        },
        MoveLimits::default(),
    );
    assert!(
        mv.duration_s >= 0.8 * 1.875 / 0.25 - 1e-3,
        "pan speed limit sets the duration: {}",
        mv.duration_s
    );
    let mut run = MoveRunner::new(mv);
    let (mut last, mut max_step) = (Pose::default(), 0.0f32);
    let mut steps = 0;
    while !run.done() {
        let p = run.tick(&mut c, 0.1).unwrap();
        assert!(
            p.pan >= last.pan - 1e-6 && p.tilt <= last.tilt + 1e-6 && p.zoom >= last.zoom - 1e-6,
            "monotone: {last:?} -> {p:?}"
        );
        max_step = max_step.max((p.pan - last.pan).abs());
        last = p;
        steps += 1;
        assert!(steps < 1000);
    }
    // Speed limit: per 0.1 s tick no more than limit * dt (with the peak factor already planned in).
    assert!(max_step <= 0.25 * 0.1 * 1.01, "{max_step}");
    let s = sim.lock().unwrap();
    assert_eq!(s.pan, (0.8f32 * 2448.0).round() as i16);
    assert_eq!(s.zoom, (0.6f32 * 16384.0).round() as u16);
}

#[test]
fn the_sim_itself_rejects_malformed_messages() {
    let mut s = SimCamera::new();
    assert_eq!(
        s.handle(&[0x81, 0x01, 0x04]),
        vec![vec![0x90, 0x60, 0x01, 0xFF]]
    );
    assert_eq!(
        s.handle(&[0x85, 0x01, 0x04, 0x07, 0x00, 0xFF]),
        vec![vec![0x90, 0x60, 0x01, 0xFF]],
        "wrong address"
    );
    assert_eq!(
        s.handle(&[0x81, 0x01, 0x7F, 0x7F, 0xFF]),
        vec![vec![0x90, 0x60, 0x02, 0xFF]]
    );
}
