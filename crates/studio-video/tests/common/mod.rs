//! Shared by the real-time and real-encoder tests: on a machine that is busy with other work
//! these measure the machine, not the code, so they say so and stand down. CI runners are the
//! authority (their load is their own).

/// The machine's one-minute load average, where the system can say.
pub fn load_average() -> Option<f64> {
    #[cfg(target_os = "linux")]
    {
        let s = std::fs::read_to_string("/proc/loadavg").ok()?;
        s.split_whitespace().next()?.parse().ok()
    }
    #[cfg(target_os = "macos")]
    {
        // "{ 1.23 4.56 7.89 }"
        let out = std::process::Command::new("sysctl")
            .args(["-n", "vm.loadavg"])
            .output()
            .ok()?;
        String::from_utf8_lossy(&out.stdout)
            .split_whitespace()
            .find_map(|w| w.parse::<f64>().ok())
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        None
    }
}

/// True (after printing why) when the load is above `STUDIO_MAX_LOAD` (default 300): the test
/// should return, reporting INCONCLUSIVE, instead of failing on a starved machine.
pub fn inconclusive_for_load(test: &str) -> bool {
    let max: f64 = std::env::var("STUDIO_MAX_LOAD")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(300.0);
    match load_average() {
        Some(l) if l > max => {
            eprintln!("INCONCLUSIVE ({test}): machine load {l:.0} is above {max:.0}; skipped");
            true
        }
        Some(l) => {
            eprintln!("{test}: machine load {l:.0}");
            false
        }
        None => false,
    }
}
