//! The pure parts of the neural matter: sizes, resizing, input layout, matte application, the
//! model list and hash check. (Running a network needs ONNX Runtime: see `tests/onnx.rs`.)

use studio_video::neural::{
    apply_matte, file_sha256_matches, model_input_size, prepare_input, resize_plane, MODELS,
};
use studio_video::Frame;

#[test]
fn the_network_size_keeps_the_aspect_and_is_a_multiple_of_32() {
    assert_eq!(model_input_size(1920, 1080, 512), (928, 512));
    assert_eq!(model_input_size(1080, 1920, 512), (512, 928));
    assert_eq!(model_input_size(512, 512, 512), (512, 512));
    let (w, h) = model_input_size(641, 479, 480);
    assert!(w % 32 == 0 && h % 32 == 0 && w >= 640 && h >= 480);
}

#[test]
fn resizing_a_plane_keeps_constants_and_the_corners_of_a_ramp() {
    let flat = vec![0.5f32; 8 * 6];
    assert!(resize_plane(&flat, 8, 6, 32, 24)
        .iter()
        .all(|v| (*v - 0.5).abs() < 1e-6));
    let ramp: Vec<f32> = (0..4 * 4).map(|i| (i % 4) as f32 / 3.0).collect();
    let big = resize_plane(&ramp, 4, 4, 16, 16);
    assert!(big[0].abs() < 0.05 && (big[15] - 1.0).abs() < 0.05);
    assert_eq!(resize_plane(&ramp, 4, 4, 4, 4), ramp, "same size is a copy");
}

#[test]
fn the_input_is_planar_rgb_scaled_to_minus_one_to_one() {
    let mut rgba = Vec::new();
    for _ in 0..4 {
        rgba.extend_from_slice(&[255, 0, 128, 255]);
    }
    let f = Frame::new(2, 2, rgba, 0);
    let t = prepare_input(&f, 2, 2);
    assert_eq!(t.len(), 12);
    assert!(
        t[..4].iter().all(|v| (*v - 1.0).abs() < 1e-6),
        "red plane first"
    );
    assert!(t[4..8].iter().all(|v| (*v + 1.0).abs() < 1e-6));
    assert!(t[8..].iter().all(|v| (*v - 0.0039).abs() < 0.01));
}

#[test]
fn the_matte_becomes_alpha_and_keeps_the_colours() {
    let f = Frame::solid(8, 8, [10, 20, 30, 255], 5);
    // A matte of 4x4: left half 1, right half 0.
    let m: Vec<f32> = (0..16).map(|i| if i % 4 < 2 { 1.0 } else { 0.0 }).collect();
    let k = apply_matte(&f, &m, 4, 4);
    assert_eq!(k.pixel(0, 3), [10, 20, 30, 255]);
    assert_eq!(k.pixel(7, 3), [10, 20, 30, 0]);
    assert_eq!(k.pts, 5);
    // An existing alpha is multiplied, not replaced.
    let half = apply_matte(&Frame::solid(2, 2, [1, 2, 3, 100], 0), &[0.5], 1, 1);
    assert_eq!(half.pixel(0, 0)[3], 50);
}

#[test]
fn models_are_only_described_never_bundled_and_hashes_are_checked() {
    assert!(MODELS
        .iter()
        .all(|m| m.source.starts_with("https://") && !m.licence.is_empty()));
    assert!(
        MODELS
            .iter()
            .all(|m| !m.name.to_lowercase().contains("corridor")),
        "CorridorKey is never listed"
    );
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("m.onnx");
    std::fs::write(&p, b"abc").unwrap();
    // SHA-256 of "abc".
    let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    assert!(file_sha256_matches(&p, abc).unwrap());
    assert!(!file_sha256_matches(&p, "00").unwrap());
}

mod store {
    use std::cell::Cell;
    use std::path::Path;

    use studio_video::neural::{Fetch, ModelError, ModelSpec, ModelStore, MODELS};

    struct Fake<'a> {
        body: &'a [u8],
        calls: Cell<u32>,
    }
    impl Fetch for Fake<'_> {
        fn fetch(&self, _url: &str, to: &Path) -> Result<(), String> {
            self.calls.set(self.calls.get() + 1);
            std::fs::write(to, self.body).map_err(|e| e.to_string())
        }
    }

    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn spec(sha: Option<&'static str>, url: Option<&'static str>) -> ModelSpec {
        ModelSpec {
            name: "test model",
            licence: "MIT",
            source: "https://example.com",
            note: "",
            url,
            size_bytes: 3,
            expected_sha256: sha,
            file_name: "m.onnx",
        }
    }

    #[test]
    fn a_pinned_model_is_downloaded_once_checked_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let store = ModelStore {
            dir: dir.path().join("models"),
        };
        let s = spec(Some(ABC), Some("https://example.com/m.onnx"));
        let f = Fake {
            body: b"abc",
            calls: Cell::new(0),
        };
        assert!(!store.is_ready(&s));
        let p = store.ensure(&s, &f).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"abc");
        assert!(store.is_ready(&s));
        store.ensure(&s, &f).unwrap();
        assert_eq!(f.calls.get(), 1, "a good file is not fetched again");
        assert!(!p.with_extension("part").exists());
    }

    #[test]
    fn a_file_that_is_not_the_pinned_one_is_deleted_and_refused() {
        let dir = tempfile::tempdir().unwrap();
        let store = ModelStore {
            dir: dir.path().to_path_buf(),
        };
        let s = spec(Some(ABC), Some("https://example.com/m.onnx"));
        let f = Fake {
            body: b"xyz",
            calls: Cell::new(0),
        };
        match store.ensure(&s, &f) {
            Err(ModelError::Mismatch { size, .. }) => assert_eq!(size, 3),
            other => panic!("{other:?}"),
        }
        assert!(!store.path_of(&s).exists());
        assert!(!store.path_of(&s).with_extension("part").exists());
        // A damaged copy already in place is replaced, not trusted.
        std::fs::write(store.path_of(&s), b"zzz").unwrap();
        let good = Fake {
            body: b"abc",
            calls: Cell::new(0),
        };
        store.ensure(&s, &good).unwrap();
        assert_eq!(std::fs::read(store.path_of(&s)).unwrap(), b"abc");
    }

    #[test]
    fn an_unpinned_model_is_never_fetched() {
        let dir = tempfile::tempdir().unwrap();
        let store = ModelStore {
            dir: dir.path().to_path_buf(),
        };
        let f = Fake {
            body: b"abc",
            calls: Cell::new(0),
        };
        for s in [
            spec(None, Some("https://example.com/m")),
            spec(Some(ABC), None),
        ] {
            assert!(matches!(store.ensure(&s, &f), Err(ModelError::Unpinned(_))));
        }
        assert_eq!(f.calls.get(), 0);
    }

    #[test]
    fn the_listed_model_is_pinned_to_a_commit_with_a_hash() {
        let m = &MODELS[0];
        let url = m.url.expect("a url");
        assert!(url.starts_with("https://huggingface.co/"));
        assert!(!url.contains("/main/"), "pinned to a commit, not a branch");
        let sha = m.expected_sha256.expect("a hash");
        assert_eq!(sha.len(), 64);
        assert!(sha.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(m.licence.contains("Apache-2.0"));
        assert!(m.size_bytes > 1_000_000);
    }
}
