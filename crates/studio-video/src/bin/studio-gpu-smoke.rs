//! Which graphics adapters on this machine can make a device? Each adapter is tried in a child
//! process, because a driver that crashes while creating a device takes the whole process with
//! it (an access violation cannot be caught). Prints one line per adapter and always exits 0:
//! it is a diagnostic for CI logs, not a gate.
//!
//!   studio-gpu-smoke            try every adapter
//!   studio-gpu-smoke --try N    (internal) try adapter N in this process

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--try") {
        let n: usize = args.get(i + 1).and_then(|s| s.parse().ok()).unwrap_or(0);
        match studio_video::gpu::try_adapter(n) {
            Ok(name) => println!("ok {name}"),
            Err(e) => {
                println!("error {e}");
                std::process::exit(3);
            }
        }
        return;
    }
    let adapters = studio_video::gpu::list_adapters();
    println!("{} adapters", adapters.len());
    let me = std::env::current_exe().expect("own path");
    for (i, name, backend, kind) in adapters {
        let out = std::process::Command::new(&me)
            .args(["--try", &i.to_string()])
            .output();
        let verdict = match out {
            Ok(o) if o.status.success() => "WORKS".to_string(),
            Ok(o) if o.status.code() == Some(3) => format!(
                "FAILED ({})",
                String::from_utf8_lossy(&o.stdout).trim().replace('\n', " ")
            ),
            Ok(o) => format!("CRASHED (exit {:?})", o.status.code()),
            Err(e) => format!("could not run: {e}"),
        };
        println!("adapter {i}: {name} [{backend}, {kind}]: {verdict}");
    }
}
