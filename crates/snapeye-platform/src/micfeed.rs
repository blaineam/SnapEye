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

    /// What the Linux recording job does with real GStreamer: speech-like bursts over white hiss, a
    /// whole 10 s recording with and without the clean-up, hiss above 4 kHz compared.
    #[test]
    fn through_gstreamer_hiss_under_speech_is_cut_by_a_real_margin() {
        let have = |e: &str| {
            Command::new("gst-inspect-1.0")
                .arg(e)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
        };
        if !(have("fdsrc") && have("audiotestsrc") && have("wavenc") && have("wavparse")) {
            eprintln!("skipped: GStreamer is not installed");
            return;
        }
        let dir = std::env::temp_dir().join(format!("micfeed-voice-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // 20 s of 300 Hz bursts with a wobble, 0.3 s on / 0.3 s off, as a 16-bit stereo wav
        let n = 48_000 * 20;
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&((36 + n * 4) as u32).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        for v in [16u32, 0x0002_0001, 48_000, 48_000 * 4, 0x0010_0004] {
            wav.extend_from_slice(&v.to_le_bytes());
        }
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&((n * 4) as u32).to_le_bytes());
        for i in 0..n {
            let t = i as f32 / 48_000.0;
            let v = if t % 0.6 < 0.3 {
                0.1 * (std::f32::consts::TAU * 300.0 * t).sin()
                    * (1.0 + 0.5 * (std::f32::consts::TAU * 5.0 * t).sin())
            } else {
                0.0
            };
            let s = ((v * 32767.0) as i16).to_le_bytes();
            wav.extend_from_slice(&s);
            wav.extend_from_slice(&s);
        }
        let voice = dir.join("voice.wav");
        std::fs::write(&voice, wav).unwrap();
        let caps = "audio/x-raw,format=F32LE,rate=48000,channels=2,layout=interleaved";
        let capture = || {
            let mut c = Command::new("gst-launch-1.0");
            c.args(
                format!(
                    "-q audiomixer name=m ! {caps} ! fdsink fd=1 audiotestsrc wave=white-noise volume=0.03 is-live=true ! audioconvert ! {caps} ! m. filesrc location={} ! wavparse ! audioconvert ! audioresample ! {caps} ! identity sync=true ! m.",
                    voice.display()
                )
                .split_whitespace(),
            );
            c
        };
        let recorder = |out: &std::path::Path| {
            Command::new("gst-launch-1.0")
                .args(
                    format!(
                        "-e fdsrc fd=0 do-timestamp=true ! {caps} ! audioconvert ! wavenc ! filesink location={}",
                        out.display()
                    )
                    .split_whitespace(),
                )
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap()
        };
        let read = |p: &std::path::Path| -> Vec<f32> {
            std::fs::read(p).unwrap()[44..]
                .as_chunks::<8>()
                .0
                .iter()
                .map(|f| f32::from_le_bytes([f[0], f[1], f[2], f[3]]))
                .collect()
        };
        let mut gains = Vec::new();
        for run in 0..3 {
            // plain: capture straight into the recorder
            let plain_wav = dir.join(format!("plain{run}.wav"));
            let mut rec = recorder(&plain_wav);
            let mut cap = capture()
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let (mut from, mut to) = (cap.stdout.take().unwrap(), rec.stdin.take().unwrap());
            let t = std::thread::spawn(move || {
                let _ = std::io::copy(&mut from, &mut to);
            });
            std::thread::sleep(std::time::Duration::from_secs(10));
            let _ = cap.kill();
            let _ = cap.wait();
            let _ = t.join();
            let _ = rec.wait();
            // cleaned
            let clean_wav = dir.join(format!("clean{run}.wav"));
            let mut rec = recorder(&clean_wav);
            let feed = MicFeed::start(capture(), rec.stdin.take().unwrap()).unwrap();
            std::thread::sleep(std::time::Duration::from_secs(10));
            feed.stop();
            let _ = rec.wait();
            let band =
                |v: &[f32]| studio_clean_metrics::band_energy_db(v, 48_000.0, 4_000.0, 12_000.0);
            let (p, c) = (read(&plain_wav), read(&clean_wav));
            let (p, c) = (band(&p), band(&c));
            println!(
                "run {run}: hiss above 4 kHz {p:.1} dB plain, {c:.1} dB cleaned ({:.1} dB)",
                p - c
            );
            gains.push(p - c);
        }
        if std::env::var_os("KEEP").is_none() {
            let _ = std::fs::remove_dir_all(&dir);
        } else {
            eprintln!("kept {}", dir.display());
        }
        let worst = gains.iter().cloned().fold(f32::MAX, f32::min);
        assert!(
            worst >= 14.0,
            "hiss only {worst} dB lower in the worst run: {gains:?}"
        );
    }
}
