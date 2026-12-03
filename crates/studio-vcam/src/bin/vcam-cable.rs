//! Plays a 1 kHz tone into a virtual audio cable's output device for N seconds (`--device NAME`,
//! `--seconds N`), through the same `CableOut` the app uses for the virtual microphone; `--list`
//! prints the output devices and the cable SnapEye would pick. CI records the cable's other end.
use studio_vcam::cable::{find_cable, Platform};
use studio_vcam::cable_out::{output_device_names, CableOut};

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let names = output_device_names();
    let platform = if cfg!(windows) {
        Platform::Windows
    } else {
        Platform::MacOs
    };
    if args.iter().any(|a| a == "--list") {
        for n in &names {
            println!("output: {n}");
        }
        match find_cable(platform, &names) {
            Some(c) => println!("cable: {} -> pick \"{}\"", c.send_to, c.pick_as_microphone),
            None => println!("cable: none"),
        }
        return;
    }
    let seconds: u64 = arg(&args, "--seconds")
        .and_then(|v| v.parse().ok())
        .unwrap_or(8);
    let device = arg(&args, "--device")
        .or_else(|| find_cable(platform, &names).map(|c| c.send_to))
        .expect("no --device and no known cable among the outputs");
    let mut out = CableOut::start(&device).expect("open the cable");
    println!("playing into {device}");
    let t0 = std::time::Instant::now();
    let mut n = 0u64;
    while t0.elapsed() < std::time::Duration::from_secs(seconds) {
        let block: Vec<f32> = (0..480)
            .map(|i| {
                let t = (n + i) as f32 / 48_000.0;
                0.5 * (2.0 * std::f32::consts::PI * 1000.0 * t).sin()
            })
            .collect();
        n += 480;
        out.push(&block, &block);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    println!("done");
}
