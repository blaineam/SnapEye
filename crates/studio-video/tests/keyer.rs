//! The bring-your-own-keyer hook, against a real child process.

use studio_video::keyer::{reference_key, ExternalKeyer, KeyedSource, Keyer};
use studio_video::sources::{ColorSource, VideoSource};
use studio_video::Frame;

const KEYER: &str = env!("CARGO_BIN_EXE_studio-test-keyer");

fn two_tone() -> Frame {
    let mut rgba = Vec::new();
    for _ in 0..4 {
        for x in 0..8 {
            rgba.extend_from_slice(if x < 4 {
                &[0, 255, 0, 255]
            } else {
                &[200, 100, 90, 255]
            });
        }
    }
    Frame::new(8, 4, rgba, 123)
}

#[test]
fn an_external_process_keys_frames_over_a_pipe() {
    let mut k = ExternalKeyer::spawn(KEYER, &[]).unwrap();
    let f = two_tone();
    for _ in 0..5 {
        let out = k.key(&f).unwrap();
        assert_eq!(out, reference_key(&f));
        assert_eq!(out.pixel(0, 0)[3], 0);
        assert_eq!(out.pixel(7, 3), [200, 100, 90, 255]);
        assert_eq!(out.pts, 123);
    }
}

#[test]
fn a_keyed_source_delivers_alpha_and_survives_a_dead_keyer() {
    let inner = ColorSource::new(8, 4, [0, 255, 0, 255]);
    let mut s = KeyedSource::new(
        Box::new(inner),
        Box::new(ExternalKeyer::spawn(KEYER, &[]).unwrap()),
    );
    let f = s.poll(5).unwrap();
    assert_eq!(f.pixel(1, 1)[3], 0);
    assert!(s.describe().contains("external keyer"));

    // A keyer that is not there is an error at start, not a crash.
    assert!(ExternalKeyer::spawn("definitely-not-a-program-snapeye", &[]).is_err());
}

#[test]
fn a_keyer_that_exits_is_reported_and_the_source_goes_quiet() {
    // `rustc --version` reads nothing and exits: the host sees a closed pipe.
    let Ok(k) = ExternalKeyer::spawn(
        std::env::var("CARGO").as_deref().unwrap_or("cargo"),
        &["--version"],
    ) else {
        return;
    };
    let mut s = KeyedSource::new(
        Box::new(ColorSource::new(8, 4, [0, 255, 0, 255])),
        Box::new(k),
    );
    assert!(s.poll(0).is_none());
    assert!(s.last_error.is_some());
}
