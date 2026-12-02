//! tone [FREQ_HZ] [SECONDS]: play a sine tone on the default output device.

#[cfg(not(windows))]
fn main() {
    eprintln!("tone only works on Windows");
    std::process::exit(2);
}

#[cfg(windows)]
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let freq = a.get(1).and_then(|s| s.parse().ok()).unwrap_or(440.0);
    let secs = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(2.0);
    if let Err(e) = snapeye_testkit::tone::play(freq, secs) {
        eprintln!("tone: {e}");
        std::process::exit(1);
    }
}
