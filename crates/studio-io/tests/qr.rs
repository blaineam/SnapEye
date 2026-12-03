//! The pairing link as a QR code that a scanner reads back exactly.
use studio_io::qr::{modules, svg};

/// Decode the module grid the way a phone's camera would (scaled up, with a quiet zone).
fn scan(w: usize, dark: &[bool]) -> String {
    let scale = 6;
    let n = (w + 8) * scale;
    let img = image_gray(n, |x, y| {
        let (mx, my) = (x / scale, y / scale);
        if mx >= 4 && my >= 4 && mx < w + 4 && my < w + 4 && dark[(my - 4) * w + mx - 4] {
            0
        } else {
            255
        }
    });
    let mut prepared = rqrr::PreparedImage::prepare_from_greyscale(n, n, |x, y| img[y * n + x]);
    let grids = prepared.detect_grids();
    assert_eq!(grids.len(), 1, "one code found");
    let mut out = vec![];
    grids[0].decode_to(&mut out).expect("decodes");
    String::from_utf8(out).unwrap()
}

fn image_gray(n: usize, f: impl Fn(usize, usize) -> u8) -> Vec<u8> {
    (0..n * n).map(|i| f(i % n, i / n)).collect()
}

#[test]
fn a_real_offer_link_scans_back_exactly() {
    let (_rx, offer) = studio_io::rtcio::Receiver::offer("127.0.0.1:0").unwrap();
    let link = format!("https://snapeye.app/app/camera/#o={offer}");
    let (w, dark) = modules(&link).unwrap();
    assert!(w >= 21 && dark.len() == w * w);
    assert_eq!(scan(w, &dark), link);
    let s = svg(&link).unwrap();
    assert!(s.starts_with("<svg") && s.contains("viewBox") && s.contains("fill=\"#fff\""));
}

#[test]
fn text_too_long_for_any_code_is_explained() {
    let e = modules(&"x".repeat(4000)).unwrap_err();
    assert!(e.contains("too long"), "{e}");
}
