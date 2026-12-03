//! QR codes for the pairing card: the link a phone's camera page opens (the pairing offer in its
//! address) as a scannable picture. Pure Rust, no system library.

use qrcode::{Color, EcLevel, QrCode};

/// The code as `(width, dark modules row by row)`, or why it does not fit (the text is too long
/// for any QR code; the longest holds about 2,900 bytes at the lowest error correction).
pub fn modules(text: &str) -> Result<(usize, Vec<bool>), String> {
    let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::L).map_err(|_| {
        "This pairing code is too long to show as a QR code. Use the link or the code instead."
            .to_owned()
    })?;
    let w = code.width();
    Ok((
        w,
        code.to_colors().iter().map(|c| *c == Color::Dark).collect(),
    ))
}

/// The code as a self-contained SVG with a four-module quiet zone, black on white (the colours
/// scanners need, whatever the page's theme).
pub fn svg(text: &str) -> Result<String, String> {
    let (w, dark) = modules(text)?;
    let n = w + 8;
    let mut path = String::new();
    for (i, d) in dark.iter().enumerate() {
        if *d {
            path.push_str(&format!("M{},{}h1v1h-1z", i % w + 4, i / w + 4));
        }
    }
    Ok(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {n} {n}\" shape-rendering=\"crispEdges\" role=\"img\" aria-label=\"QR code\"><rect width=\"{n}\" height=\"{n}\" fill=\"#fff\"/><path d=\"{path}\" fill=\"#000\"/></svg>"
    ))
}
