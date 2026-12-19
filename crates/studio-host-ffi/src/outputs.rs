//! Outputs the macOS host drives itself from the engine's hooks: the virtual camera's picture ring (read by the
//! camera extension) and the program sound played into a virtual audio cable (BlackHole, Loopback, ...).

use std::sync::{mpsc, Mutex};
use std::time::Instant;

use studio_host::Frame;
use studio_vcam::{Producer, Ring, VcamFormat};

pub struct Outs {
    started: Instant,
    vcam: Mutex<Option<Producer>>,
    #[cfg(target_os = "macos")]
    cable: Mutex<Option<studio_vcam::cable_out::CableOut>>,
}

impl Outs {
    pub fn new() -> Self {
        Outs {
            started: Instant::now(),
            vcam: Mutex::new(None),
            #[cfg(target_os = "macos")]
            cable: Mutex::new(None),
        }
    }

    /// Create the picture ring at `path` (the camera extension reads the same file) and start feeding it.
    pub fn vcam_start(&self, path: &std::path::Path) -> Result<(), String> {
        let fmt = VcamFormat {
            width: 640,
            height: 360,
            fps: 30,
        };
        let ring = Ring::create_file(path, 4, VcamFormat::MAX, fmt).map_err(|e| e.to_string())?;
        *self.vcam.lock().map_err(|e| e.to_string())? = Some(Producer::new(ring));
        Ok(())
    }

    pub fn vcam_stop(&self) {
        if let Ok(mut g) = self.vcam.lock() {
            if let Some(p) = g.take() {
                p.close();
            }
        }
    }

    /// Each engine tick: the program picture (RGBA) goes into the ring as BGRA.
    pub fn on_tick(&self, frame: Option<&Frame>) {
        let Ok(g) = self.vcam.lock() else { return };
        let Some(p) = g.as_ref() else { return };
        let now = self.started.elapsed().as_micros() as u64;
        let Some(f) = frame else {
            p.beat(now);
            return;
        };
        let want = VcamFormat {
            width: f.width,
            height: f.height,
            fps: 30,
        };
        let cur = p.ring().format();
        if (cur.width, cur.height) != (want.width, want.height) && p.set_format(want).is_err() {
            return;
        }
        let mut bgra = f.rgba.clone();
        for px in bgra.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
        let _ = p.push(&bgra, now, now);
    }

    /// Each engine audio block (48 kHz stereo): into the cable when one is open.
    pub fn on_audio(&self, left: &[f32], right: &[f32]) {
        #[cfg(target_os = "macos")]
        if let Ok(mut g) = self.cable.lock() {
            if let Some(c) = g.as_mut() {
                c.push(left, right);
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (left, right);
    }

    /// Names of the audio output devices (a virtual cable shows up here once installed).
    pub fn mic_devices() -> Vec<String> {
        #[cfg(target_os = "macos")]
        return within(
            AUDIO_PATIENCE,
            Vec::new(),
            studio_vcam::cable_out::output_device_names,
        );
        #[cfg(not(target_os = "macos"))]
        Vec::new()
    }

    pub fn mic_start(&self, device: &str) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        {
            let name = device.to_string();
            let c = within(
                AUDIO_PATIENCE,
                Err("The audio system did not answer".to_string()),
                move || studio_vcam::cable_out::CableOut::start(&name),
            )?;
            *self.cable.lock().map_err(|e| e.to_string())? = Some(c);
            Ok(())
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = device;
            Err("The virtual microphone output is only available on the Mac".into())
        }
    }

    /// Whether the program sound is being played into a device now (moving it to another device is then not a new start).
    pub fn mic_running(&self) -> bool {
        #[cfg(target_os = "macos")]
        return self.cable.lock().is_ok_and(|g| g.is_some());
        #[cfg(not(target_os = "macos"))]
        false
    }

    pub fn mic_stop(&self) {
        #[cfg(target_os = "macos")]
        if let Ok(mut g) = self.cable.lock() {
            *g = None;
        }
    }
}

impl Default for Outs {
    fn default() -> Self {
        Self::new()
    }
}

/// How long a CoreAudio call may take before the host gives up. When the audio daemon is stuck the calls can block
/// for minutes; the app must not freeze with them.
pub const AUDIO_PATIENCE: std::time::Duration = std::time::Duration::from_secs(4);

/// Run `work` on its own thread and wait at most `patience`; `fallback` when it does not finish (the thread is left
/// to finish on its own).
pub fn within<T: Send + 'static>(
    patience: std::time::Duration,
    fallback: T,
    work: impl FnOnce() -> T + Send + 'static,
) -> T {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    rx.recv_timeout(patience).unwrap_or(fallback)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stuck_call_gives_up_and_a_quick_one_answers() {
        let t = std::time::Instant::now();
        let slow = within(std::time::Duration::from_millis(100), "fallback", || {
            std::thread::sleep(std::time::Duration::from_secs(3));
            "slow"
        });
        assert_eq!(slow, "fallback");
        assert!(t.elapsed() < std::time::Duration::from_secs(2));
        assert_eq!(
            within(std::time::Duration::from_secs(2), "fallback", || "quick"),
            "quick"
        );
    }
}
