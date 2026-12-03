//! The real neural matter: MODNet's pinned ONNX file (downloaded and checked through the model
//! store, never bundled) run through ONNX Runtime on a synthetic portrait. CI runs it in the
//! `studio-onnx` job (`STUDIO_REQUIRE_ORT=1`); elsewhere it skips without the runtime library
//! (`ORT_DYLIB_PATH`) or the network.
#![cfg(feature = "onnx")]

use studio_video::keyer::Keyer;
use studio_video::neural::{CurlFetch, ModelStore, OnnxMatter, MODELS};
use studio_video::Frame;

/// A head and shoulders in skin and shirt colours on a plain wall.
fn portrait(w: u32, h: u32) -> Frame {
    let mut f = Frame::solid(w, h, [200, 205, 210, 255], 0);
    let (cx, cy) = (w as f32 / 2.0, h as f32 * 0.38);
    for y in 0..h {
        for x in 0..w {
            let (dx, dy) = (x as f32 - cx, y as f32 - cy);
            let head = (dx / (w as f32 * 0.14)).powi(2) + (dy / (h as f32 * 0.2)).powi(2) < 1.0;
            let body = y as f32 > h as f32 * 0.62
                && (x as f32 - cx).abs() < w as f32 * 0.3 * (y as f32 / h as f32);
            let i = (y as usize * w as usize + x as usize) * 4;
            if head {
                f.rgba[i..i + 4].copy_from_slice(&[224, 172, 140, 255]);
            } else if body {
                f.rgba[i..i + 4].copy_from_slice(&[40, 60, 120, 255]);
            }
        }
    }
    f
}

#[test]
fn the_real_model_downloads_checks_and_mattes_a_portrait() {
    let required = std::env::var("STUDIO_REQUIRE_ORT").is_ok();
    if std::env::var_os("ORT_DYLIB_PATH").is_none() {
        assert!(!required, "ONNX Runtime is required here");
        return;
    }
    let dir = std::env::var_os("STUDIO_MODEL_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("studio-models"));
    let store = ModelStore { dir };
    let path = match store.ensure(&MODELS[0], &CurlFetch) {
        Ok(p) => p,
        Err(e) => {
            assert!(!required, "the model could not be fetched: {e}");
            return;
        }
    };
    assert!(
        store.is_ready(&MODELS[0]),
        "the file matches its pinned hash"
    );
    let mut matter = OnnxMatter::load(&path, None, 512).expect("the model loads");
    let f = portrait(640, 480);
    let keyed = matter.key(&f).expect("the model runs");
    assert_eq!((keyed.width, keyed.height), (640, 480));
    // The matte is a real picture of something: not flat, not a copy of the input's alpha.
    let alphas: Vec<u8> = keyed.rgba.chunks(4).map(|p| p[3]).collect();
    let (lo, hi) = (alphas.iter().min().unwrap(), alphas.iter().max().unwrap());
    assert!(
        hi - lo > 100,
        "the matte has both foreground and background ({lo}..{hi})"
    );
    // The colours are the input's: matting changes alpha only.
    assert_eq!(keyed.pixel(10, 10)[..3], f.pixel(10, 10)[..3]);
    // Same picture, same matte.
    let again = matter.key(&f).unwrap();
    assert_eq!(keyed.max_diff(&again), 0, "deterministic");
}
