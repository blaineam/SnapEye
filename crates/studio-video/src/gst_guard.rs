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

#[cfg(all(test, unix))]
mod tests {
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
