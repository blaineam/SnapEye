//! Quick-mode microphone clean-up for recorders that are a separate media pipeline (Linux:
//! `gst-launch-1.0`). A capture process writes the microphone as raw 48 kHz stereo `f32` to its
//! standard output; a thread runs [`MicCleaner`] on it and writes the cleaned sound into the
//! recorder's standard input, which the pipeline reads with `fdsrc`. Stopping closes the recorder's
//! input, so it sees a clean end of stream.

use std::io::{Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::thread::JoinHandle;

use snapeye_core::micclean::MicCleaner;

/// One frame is two `f32`s.
const FRAME_BYTES: usize = 8;

pub struct MicFeed {
    capture: Child,
    thread: Option<JoinHandle<()>>,
}

impl MicFeed {
    /// Start `capture` (its standard output must carry raw stereo `f32le` at 48 kHz) and feed the
    /// cleaned result into `sink`.
    pub fn start(mut capture: Command, sink: ChildStdin) -> std::io::Result<MicFeed> {
        let mut child = capture
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let out = child
            .stdout
            .take()
            .ok_or_else(|| std::io::Error::other("no output from the microphone capture"))?;
        let thread = std::thread::Builder::new()
            .name("mic-clean".into())
            .spawn(move || pump(out, sink))?;
        Ok(MicFeed {
            capture: child,
            thread: Some(thread),
        })
    }

    /// Stop capturing, finish the thread and close the recorder's input.
    pub fn stop(mut self) {
        let _ = self.capture.kill();
        let _ = self.capture.wait();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for MicFeed {
    fn drop(&mut self) {
        let _ = self.capture.kill();
        let _ = self.capture.wait();
    }
}

/// Read, clean and forward until the capture ends or the recorder stops listening.
fn pump(mut from: impl Read, mut to: impl Write) {
    let mut cleaner = MicCleaner::new();
    let mut bytes = vec![0u8; 4096];
    let mut have = 0usize;
    let mut samples: Vec<f32> = Vec::with_capacity(1024);
    let mut out: Vec<u8> = Vec::with_capacity(4096);
    loop {
        let n = match from.read(&mut bytes[have..]) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        have += n;
        let whole = have / FRAME_BYTES * FRAME_BYTES;
        if whole == 0 {
            continue;
        }
        samples.clear();
        samples.extend(
            bytes[..whole]
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| f32::from_le_bytes(*b)),
        );
        cleaner.clean_stream(&mut samples);
        out.clear();
        out.extend(samples.iter().flat_map(|v| v.to_le_bytes()));
        if to.write_all(&out).is_err() {
            break;
        }
        bytes.copy_within(whole..have, 0);
        have -= whole;
    }
    let _ = to.flush();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reader that hands out its bytes a few at a time, as a pipe does.
    struct Trickle<'a>(&'a [u8], usize);
    impl Read for Trickle<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.0.len().min(self.1).min(buf.len());
            buf[..n].copy_from_slice(&self.0[..n]);
            self.0 = &self.0[n..];
            Ok(n)
        }
    }

    fn bytes_of(v: &[f32]) -> Vec<u8> {
        v.iter().flat_map(|x| x.to_le_bytes()).collect()
    }

    #[test]
    fn the_stream_comes_out_whole_and_the_same_for_any_read_size() {
        let (speech, _) = studio_clean_metrics::speech_like(48_000.0, 4.0, 3);
        let stereo: Vec<f32> = speech.iter().flat_map(|v| [*v, *v]).collect();
        let input = bytes_of(&stereo);
        let (mut a, mut b) = (Vec::new(), Vec::new());
        pump(Trickle(&input, 4096), &mut a);
        pump(Trickle(&input, 13), &mut b); // odd sizes split frames
        assert_eq!(a.len(), input.len(), "no sound lost or added");
        assert_eq!(
            a, b,
            "the result does not depend on how the pipe delivers it"
        );
    }

    #[test]
    fn a_dead_recorder_ends_the_pump() {
        struct Gone;
        impl Write for Gone {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let input = vec![0u8; 8 * 4800];
        pump(Trickle(&input, 4096), Gone);
    }

    /// Real GStreamer, when it is installed: a tone with hiss goes through the capture process,
    /// the cleaner thread and an `fdsrc` recorder, and comes out with a lower noise floor.
    #[test]
    fn through_gstreamer_the_noise_floor_drops() {
        let have = |e: &str| {
            Command::new("gst-inspect-1.0")
                .arg(e)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
        };
        if !(have("fdsrc") && have("audiotestsrc") && have("wavenc") && have("audiomixer")) {
            eprintln!("skipped: GStreamer is not installed");
            return;
        }
        let dir = std::env::temp_dir().join(format!("micfeed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("out.wav");
        let caps = "audio/x-raw,format=F32LE,rate=48000,channels=2,layout=interleaved";
        // hiss at about -34 dBFS under a quiet 300 Hz hum-free tone
        let mut capture = Command::new("gst-launch-1.0");
        capture.args(
            format!(
                "-q audiomixer name=m ! {caps} ! fdsink fd=1 audiotestsrc wave=white-noise volume=0.02 num-buffers=800 samplesperbuffer=480 ! {caps} ! m. audiotestsrc wave=sine freq=300 volume=0.1 num-buffers=800 samplesperbuffer=480 ! {caps} ! m."
            )
            .split_whitespace(),
        );
        let mut rec = Command::new("gst-launch-1.0")
            .args(
                format!(
                    "-e fdsrc fd=0 do-timestamp=true ! {caps} ! audioconvert ! wavenc ! filesink location={}",
                    wav.display()
                )
                .split_whitespace(),
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let feed = MicFeed::start(capture, rec.stdin.take().unwrap()).unwrap();
        std::thread::sleep(std::time::Duration::from_secs(10));
        feed.stop(); // closes the recorder's input: end of stream
        let _ = rec.wait();
        let data = std::fs::read(&wav).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(data.len() > 44 + 48_000 * 8, "the recording has sound");
        let pcm: Vec<f32> = data[44..]
            .as_chunks::<8>()
            .0
            .iter()
            .map(|f| f32::from_le_bytes([f[0], f[1], f[2], f[3]]))
            .collect();
        // after the noise floor has been heard, the hiss between the tone's harmonics is lower
        let tail = &pcm[pcm.len() - 3 * 48_000..];
        let hiss = studio_clean_metrics::band_energy_db(tail, 48_000.0, 4_000.0, 12_000.0);
        let raw_hiss = -34.0 - 10.0 * (24_000.0f32 / 8_000.0).log10() + 0.0;
        println!("hiss above 4 kHz: {hiss:.1} dB; unprocessed would be about {raw_hiss:.1} dB");
        assert!(hiss < raw_hiss - 6.0, "hiss only {hiss} dB");
    }
}
