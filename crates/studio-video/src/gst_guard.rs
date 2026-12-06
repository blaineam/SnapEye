//! Keeps the `gst-launch-1.0` decoders from outliving SnapEye.
//!
//! Each clip or isolated-source reader runs a `gst-launch-1.0` child that writes decoded data to a
//! pipe. A reader stops its child when it is dropped, but a process that ends another way (a
//! `process::exit` while a reader thread still holds one, a test run that is stopped part way)
//! never drops it, and the child is left running under `launchd` for days.
//!
//! Two things close that gap on Unix:
//! - every live child's process id is recorded, and an exit hook kills whatever is still recorded
//!   when this process exits normally;
//! - on Linux the child is also told to die with its parent (`PR_SET_PDEATHSIG`), which covers a
//!   parent that is killed outright. macOS has no equivalent, so a hard kill there can still leave
//!   a child behind; it ends when its pipe closes or when it is stopped by hand.

use std::process::Command;

#[cfg(unix)]
mod imp {
    use std::process::Command;
    use std::sync::{Mutex, Once};

    pub(super) static LIVE: Mutex<Vec<u32>> = Mutex::new(Vec::new());
    static HOOK: Once = Once::new();

    extern "C" fn reap() {
        // `try_lock`: an exit hook must never wait on a lock another thread holds.
        if let Ok(live) = LIVE.try_lock() {
            for &pid in live.iter() {
                // SAFETY: `kill` takes plain integers; a pid that has already gone is harmless.
                unsafe {
                    libc::kill(pid as libc::pid_t, libc::SIGKILL);
                }
            }
        }
    }

    pub fn prepare(cmd: &mut Command) {
        HOOK.call_once(|| {
            // SAFETY: `reap` is an `extern "C"` function that only calls `kill`.
            unsafe {
                libc::atexit(reap);
            }
        });
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::process::CommandExt;
            // SAFETY: runs between fork and exec and only makes one async-signal-safe call.
            unsafe {
                cmd.pre_exec(|| {
                    libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                    Ok(())
                });
            }
        }
        #[cfg(not(target_os = "linux"))]
        let _ = cmd;
    }

    pub fn track(pid: u32) {
        if let Ok(mut live) = LIVE.lock() {
            live.push(pid);
        }
    }

    pub fn untrack(pid: u32) {
        if let Ok(mut live) = LIVE.lock() {
            live.retain(|&p| p != pid);
        }
    }
}

#[cfg(not(unix))]
mod imp {
    use std::process::Command;

    pub fn prepare(_: &mut Command) {}
    pub fn track(_: u32) {}
    pub fn untrack(_: u32) {}
}

/// Call before spawning a decoder child.
pub fn prepare(cmd: &mut Command) {
    imp::prepare(cmd);
}

/// Record a decoder child that is now running.
pub fn track(pid: u32) {
    imp::track(pid);
}

/// Forget a decoder child that has been stopped and waited for.
pub fn untrack(pid: u32) {
    imp::untrack(pid);
}

/// Kill a child by process id (from another thread than the one waiting on it).
pub fn kill(pid: u32) {
    #[cfg(unix)]
    // SAFETY: `kill` takes plain integers; a pid that has already gone is harmless.
    unsafe {
        libc::kill(pid as libc::pid_t, libc::SIGKILL);
    }
    #[cfg(not(unix))]
    {
        let _ = Command::new("taskkill")
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
}

/// Kills a child that has not finished `limit` after this was made; disarmed when dropped.
/// A pipeline that hangs then becomes an error in minutes, not a job that runs for hours.
pub struct Watchdog {
    done: Option<std::sync::mpsc::Sender<()>>,
    /// 0 armed, 1 fired (the child was killed), 2 disarmed.
    state: std::sync::Arc<std::sync::atomic::AtomicU8>,
}

impl Watchdog {
    pub fn arm(pid: u32, limit: std::time::Duration) -> Watchdog {
        use std::sync::atomic::{AtomicU8, Ordering::SeqCst};
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let state = std::sync::Arc::new(AtomicU8::new(0));
        let s2 = state.clone();
        let _ = std::thread::Builder::new()
            .name("studio-gst-watchdog".into())
            .spawn(move || {
                if rx.recv_timeout(limit).is_err()
                    && s2.compare_exchange(0, 1, SeqCst, SeqCst).is_ok()
                {
                    eprintln!("studio: a GStreamer process ran past {limit:?}; it is killed");
                    kill(pid);
                }
            });
        Watchdog {
            done: Some(tx),
            state,
        }
    }

    /// Whether the limit passed and the child was killed.
    pub fn fired(&self) -> bool {
        self.state.load(std::sync::atomic::Ordering::SeqCst) == 1
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        use std::sync::atomic::Ordering::SeqCst;
        // Disarm before the channel closes, so the woken thread does not kill a pid that may by
        // now belong to something else.
        let _ = self.state.compare_exchange(0, 2, SeqCst, SeqCst);
        self.done.take();
    }
}

/// Run `cmd` to its end like `Command::output`, but kill it after `limit` and return an error.
pub fn run_bounded(
    cmd: &mut Command,
    limit: std::time::Duration,
) -> std::io::Result<std::process::Output> {
    use std::io::Read;
    use std::process::Stdio;
    prepare(cmd);
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let pid = child.id();
    let guard = Watchdog::arm(pid, limit);
    let mut so = child.stdout.take().expect("piped");
    let mut se = child.stderr.take().expect("piped");
    let ho = std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = so.read_to_end(&mut v);
        v
    });
    let he = std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = se.read_to_end(&mut v);
        v
    });
    let stdout = ho.join().unwrap_or_default();
    let stderr = he.join().unwrap_or_default();
    let status = child.wait()?;
    let timed_out = guard.fired();
    drop(guard);
    if timed_out {
        return Err(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            format!("GStreamer ran past {limit:?} and was killed"),
        ));
    }
    Ok(std::process::Output {
        status,
        stdout,
        stderr,
    })
}

#[cfg(all(test, unix))]
mod tests {
    #[test]
    fn a_process_that_runs_past_its_limit_is_killed_and_reported() {
        let began = std::time::Instant::now();
        let r = run_bounded(
            Command::new("sleep").arg("30"),
            std::time::Duration::from_millis(300),
        );
        assert!(began.elapsed() < std::time::Duration::from_secs(10));
        assert_eq!(r.unwrap_err().kind(), std::io::ErrorKind::TimedOut);
        let ok = run_bounded(
            Command::new("echo").arg("hi"),
            std::time::Duration::from_secs(30),
        )
        .unwrap();
        assert!(ok.status.success());
        assert_eq!(String::from_utf8_lossy(&ok.stdout).trim(), "hi");
    }

    use super::*;

    #[test]
    fn tracking_adds_and_removes_a_pid() {
        track(4_000_001);
        track(4_000_002);
        untrack(4_000_001);
        let live = imp::LIVE.lock().unwrap();
        assert!(!live.contains(&4_000_001));
        assert!(live.contains(&4_000_002));
        drop(live);
        untrack(4_000_002);
    }
}
