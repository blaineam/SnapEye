use snapeye_core::Settings;
use std::process::ExitCode;

fn main() -> ExitCode {
    let cmd = std::env::args().nth(1).unwrap_or_else(|| "doctor".into());
    match cmd.as_str() {
        "doctor" => {
            let backend = snapeye_platform::default_backend();
            let c = backend.capabilities();
            println!(
                "SnapEye {} — backend: {}",
                env!("CARGO_PKG_VERSION"),
                backend.name()
            );
            for (label, on) in [
                ("screen", c.screen),
                ("window", c.window),
                ("region", c.region),
                ("video", c.video),
                ("system audio", c.system_audio),
                ("microphone", c.microphone),
                ("webcam", c.webcam),
                ("global hotkeys", c.global_hotkeys),
            ] {
                println!("  {label:<15}{}", if on { "yes" } else { "no" });
            }
            for n in c.notes {
                println!("  note: {n}");
            }
            ExitCode::SUCCESS
        }
        "settings" => {
            println!("{:#?}", Settings::default());
            ExitCode::SUCCESS
        }
        other => {
            eprintln!("unknown command '{other}'. try: doctor | settings");
            ExitCode::from(2)
        }
    }
}
