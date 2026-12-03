//! Creates the virtual microphone (Linux) and keeps it for `--seconds N`, then removes it. CI uses it
//! to prove the device appears, carries audio and is gone afterwards.

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let seconds: u64 = args
        .iter()
        .position(|a| a == "--seconds")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse().ok())
        .unwrap_or(10);
    #[cfg(target_os = "linux")]
    {
        // `--tone` plays a 1 kHz sine through SnapEye's own feed (the path the app uses for the
        // program audio) so a test can record it back from the microphone.
        let tone = args.iter().any(|a| a == "--tone");
        let mut mic = studio_vcam::platform::linux::LinuxMic::start("SnapEye Microphone")
            .expect("create virtual microphone");
        println!("sink=snapeye_microphone_sink source=snapeye_microphone");
        let t0 = std::time::Instant::now();
        let mut n = 0u64;
        while t0.elapsed() < std::time::Duration::from_secs(seconds) {
            if tone {
                let block: Vec<f32> = (0..480)
                    .map(|i| {
                        let t = (n + i) as f32 / 48_000.0;
                        0.5 * (2.0 * std::f32::consts::PI * 1000.0 * t).sin()
                    })
                    .collect();
                n += 480;
                mic.push(&block, &block)
                    .expect("play into the microphone sink");
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        drop(mic);
        println!("removed");
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = seconds;
        eprintln!("vcam-mic is Linux only; see design/STUDIO-VCAM.md for the other systems");
        std::process::exit(2);
    }
}
