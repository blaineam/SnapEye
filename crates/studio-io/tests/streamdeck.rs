use std::sync::{Arc, Mutex};
use studio_io::streamdeck::*;

mod control_support {
    include!("control_support.rs");
}

#[test]
fn models_are_recognised_by_usb_id() {
    assert_eq!(model_for(0x0fd9, 0x006c).unwrap().keys, 32);
    assert_eq!(model_for(0x0fd9, 0x0080).unwrap().name, "Stream Deck MK.2");
    assert!(model_for(0x1234, 0x006c).is_none());
}

#[test]
fn input_reports_become_key_states_and_single_presses() {
    let m = MODELS[0];
    assert_eq!(
        decode_keys(&m, &input_report(&m, &[0, 14]))
            .unwrap()
            .iter()
            .filter(|d| **d)
            .count(),
        2
    );
    assert!(
        decode_keys(&m, &[2, 0, 15, 0, 1]).is_none(),
        "wrong report id"
    );
    assert!(decode_keys(&m, &[1, 0, 15, 0, 1, 1]).is_none(), "truncated");
    let mut t = KeyTracker::default();
    let down = decode_keys(&m, &input_report(&m, &[3])).unwrap();
    assert_eq!(t.presses(&down), vec![3]);
    assert!(t.presses(&down).is_empty(), "held keys do not repeat");
    assert!(t
        .presses(&decode_keys(&m, &input_report(&m, &[])).unwrap())
        .is_empty());
    assert_eq!(t.presses(&down), vec![3]);
}

#[test]
fn image_upload_is_paged_with_the_documented_header() {
    let jpeg: Vec<u8> = (0..2500).map(|i| (i % 251) as u8).collect();
    let pages = image_packets(7, &jpeg);
    assert_eq!(pages.len(), 3);
    assert!(pages.iter().all(|p| p.len() == 1024));
    assert_eq!(&pages[0][..8], [0x02, 0x07, 7, 0, 0xf8, 0x03, 0, 0]); // 1016 bytes = 0x03f8
    assert_eq!(&pages[1][..8], [0x02, 0x07, 7, 0, 0xf8, 0x03, 1, 0]);
    assert_eq!(
        &pages[2][..8],
        [
            0x02,
            0x07,
            7,
            1,
            (2500 - 2032) as u8,
            ((2500 - 2032) >> 8) as u8,
            2,
            0
        ]
    );
    let rebuilt: Vec<u8> = [&pages[0][8..], &pages[1][8..], &pages[2][8..8 + 468]].concat();
    assert_eq!(rebuilt, jpeg);
}

#[test]
fn feature_reports_are_32_bytes() {
    assert_eq!(&brightness_report(70)[..3], [3, 8, 70]);
    assert_eq!(brightness_report(250)[2], 100);
    assert_eq!(brightness_report(1).len(), 32);
    assert_eq!(&reset_report()[..2], [3, 2]);
}

#[test]
fn faces_are_real_jpegs_of_the_right_size() {
    let j = solid_jpeg(72, face_color(true, false, false));
    assert_eq!(&j[..2], [0xff, 0xd8]);
    let img = image::load_from_memory_with_format(&j, image::ImageFormat::Jpeg).unwrap();
    assert_eq!((img.width(), img.height()), (72, 72));
    let px = img.to_rgb8().get_pixel(10, 10).0;
    assert!(px[1] > px[0] && px[1] > px[2], "a lit key is green: {px:?}");
    // No face is yellow, gold or amber (red and green high, blue low).
    for (a, p, d) in [
        (false, false, false),
        (true, false, false),
        (false, true, false),
        (false, false, true),
    ] {
        let c = face_color(a, p, d);
        assert!(!(c[0] > 150 && c[1] > 120 && c[2] < 100), "{c:?}");
    }
}

#[test]
fn keys_run_the_show_and_faces_follow_it() {
    let (ctl, _) = control_support::controller();
    let model = MODELS[0];
    let fake = Arc::new(Mutex::new(FakeDeck::default()));
    let layout = vec![
        Some("preview:wide".to_owned()),
        Some("preview:speaker".to_owned()),
        Some("cut".to_owned()),
        None,
        Some("standby".to_owned()),
    ];
    let mut deck = Deck::new(Box::new(fake.clone()), model, layout, ctl.clone(), 80).unwrap();
    assert_eq!(&fake.lock().unwrap().features[0][..2], [3, 2]);
    assert_eq!(&fake.lock().unwrap().features[1][..3], [3, 8, 80]);

    deck.refresh().unwrap();
    let first_upload = fake.lock().unwrap().writes.len();
    assert!(first_upload >= 15, "every key gets a face: {first_upload}");
    deck.refresh().unwrap();
    assert_eq!(
        fake.lock().unwrap().writes.len(),
        first_upload,
        "unchanged faces are not re-sent"
    );

    // Press key 1 (preview SPEAKER) then key 2 (cut).
    fake.lock()
        .unwrap()
        .inputs
        .push_back(input_report(&model, &[1]));
    fake.lock()
        .unwrap()
        .inputs
        .push_back(input_report(&model, &[]));
    fake.lock()
        .unwrap()
        .inputs
        .push_back(input_report(&model, &[2]));
    for _ in 0..3 {
        assert!(deck.poll(10).unwrap().is_empty());
    }
    assert!(
        ctl.state().status.contains("SPEAKER"),
        "{}",
        ctl.state().status
    );
    assert!(
        fake.lock().unwrap().writes.len() > first_upload,
        "faces changed after the press"
    );

    // Standby lights its key.
    let before = fake.lock().unwrap().writes.len();
    fake.lock()
        .unwrap()
        .inputs
        .push_back(input_report(&model, &[4]));
    deck.poll(10).unwrap();
    assert_eq!(ctl.state().status, "On standby");
    assert!(fake.lock().unwrap().writes.len() > before);

    // A key bound to nothing does nothing; a key bound to an id the show lacks reports a failure.
    fake.lock()
        .unwrap()
        .inputs
        .push_back(input_report(&model, &[]));
    fake.lock()
        .unwrap()
        .inputs
        .push_back(input_report(&model, &[3]));
    assert!(deck.poll(10).unwrap().is_empty());
    assert!(deck.poll(10).unwrap().is_empty());
    let mut bad = Deck::new(
        Box::new(fake.clone()),
        model,
        vec![Some("nonsense".into())],
        ctl,
        50,
    )
    .unwrap();
    fake.lock()
        .unwrap()
        .inputs
        .push_back(input_report(&model, &[0]));
    let fails = bad.poll(10).unwrap();
    assert_eq!(fails.len(), 1);
    assert!(fails[0].contains("nonsense"));
}

#[test]
fn labels_wrap_to_the_key_and_are_drawn_in_white() {
    use studio_io::streamdeck::{face_jpeg, wrap_label};
    assert_eq!(wrap_label("Cut", 9, 3), ["Cut"]);
    assert_eq!(wrap_label("Preview wide", 9, 3), ["Preview", "wide"]);
    assert_eq!(wrap_label("Extraordinarily", 9, 3), ["Extraordi", "narily"]);
    assert_eq!(wrap_label("a b c d e f g h i j k l", 3, 2).len(), 2);
    assert!(wrap_label("", 9, 3).is_empty());

    let color = face_color(false, false, false);
    let plain = image::load_from_memory(&face_jpeg(72, color, ""))
        .unwrap()
        .to_rgb8();
    let text = image::load_from_memory(&face_jpeg(72, color, "CUT"))
        .unwrap()
        .to_rgb8();
    assert_eq!(text.dimensions(), (72, 72));
    let white = |i: &image::RgbImage| i.pixels().filter(|p| p.0.iter().all(|&c| c > 200)).count();
    assert_eq!(white(&plain), 0);
    assert!(white(&text) > 40, "the letters are drawn: {}", white(&text));
    // the text sits in the middle band, not the corners
    assert!(text.get_pixel(1, 1).0.iter().all(|&c| c < 120));
    // different words give different faces
    assert_ne!(face_jpeg(72, color, "CUT"), face_jpeg(72, color, "FADE"));
}

#[test]
fn a_changed_label_redraws_the_key() {
    let (ctl, _) = control_support::controller();
    let fake = Arc::new(Mutex::new(FakeDeck::default()));
    let mut deck = Deck::new(
        Box::new(fake.clone()),
        MODELS[0],
        vec![Some("cut".to_owned())],
        ctl,
        80,
    )
    .unwrap();
    deck.refresh().unwrap();
    // faces now carry the control's label, so the key-0 upload differs from a plain face
    let pages: Vec<Vec<u8>> = fake.lock().unwrap().writes.clone();
    let plain = image_packets(0, &solid_jpeg(72, face_color(false, true, false)));
    assert_ne!(
        &pages[..plain.len().min(pages.len())],
        &plain[..plain.len().min(pages.len())]
    );
}
