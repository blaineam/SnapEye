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
        let mic = studio_vcam::platform::linux::VirtualMic::create("SnapEye Microphone")
            .expect("create virtual microphone");
        println!("sink={} source={}", mic.sink_name, mic.source_name);
        std::thread::sleep(std::time::Duration::from_secs(seconds));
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
