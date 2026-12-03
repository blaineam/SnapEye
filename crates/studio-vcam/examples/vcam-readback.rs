//! Windows: open the SnapEye virtual camera through SnapEye's own Media Foundation capture path and
//! write what it delivers. `cargo run --example vcam-readback -- OUT.bgra [frames] [name]`.
//! Prints `size WxH fps F measured M`, so CI can check resolution and rate. Exit 4 = camera not
//! listed (the runner may not support Media Foundation virtual cameras).

#[cfg(windows)]
fn main() {
    use snapeye_core::camera::CameraChoice;
    use snapeye_platform::studio_win::{list_cameras, open_camera};
    use std::time::{Duration, Instant};

    let a: Vec<String> = std::env::args().collect();
    let out = a.get(1).expect("OUT file");
    let want: u64 = a.get(2).and_then(|v| v.parse().ok()).unwrap_or(30);
    let name = a.get(3).cloned().unwrap_or_else(|| "SnapEye Camera".into());

    let cams = list_cameras();
    println!(
        "cameras: {:?}",
        cams.iter().map(|c| c.name.clone()).collect::<Vec<_>>()
    );
    if !cams.iter().any(|c| c.name.contains(&name)) {
        eprintln!("no camera named {name}");
        std::process::exit(4);
    }
    let cam = open_camera(&CameraChoice::Named(name), None).expect("open the camera");
    println!(
        "opened {} {}x{} @{}",
        cam.name, cam.width, cam.height, cam.fps
    );
    let mut data = Vec::new();
    let (mut last, mut got) = (cam.latest.seq(), 0u64);
    let mut dims = (0, 0);
    let t0 = Instant::now();
    while got < want && t0.elapsed() < Duration::from_secs(30) {
        let s = cam.latest.seq();
        if s != last {
            last = s;
            if let Some(f) = cam.latest.get() {
                if got == 0 {
                    dims = (f.width, f.height);
                }
                assert_eq!((f.width, f.height), dims, "the size changed mid-stream");
                data.extend_from_slice(&f.bgra);
                got += 1;
            }
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    let secs = t0.elapsed().as_secs_f64();
    std::fs::write(out, &data).expect("write");
    println!(
        "size {}x{} fps {} measured {:.1} frames {got}",
        dims.0,
        dims.1,
        cam.fps,
        got as f64 / secs
    );
    if got < want {
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Windows only");
}
