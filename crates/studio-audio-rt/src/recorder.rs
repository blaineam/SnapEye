//! Multitrack recording: one mono WAV per input, all started on the same block so every file has
//! the same length and the same zero point (sample-accurate alignment). Disk writes happen on a
//! writer thread, never in the audio callback.

use std::collections::BTreeMap;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;

use crate::flac::FlacWriter;
use crate::wav::WavWriter;

/// How each track is stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Format {
    /// 32-bit float WAV: exact, large.
    #[default]
    WavFloat,
    /// 24-bit FLAC, written as it goes: lossless against 24 bits, about half the size.
    Flac24,
}

enum Track {
    Wav(WavWriter<File>),
    Flac(FlacWriter<File>),
}

impl Track {
    fn write(&mut self, b: &[f32]) -> io::Result<()> {
        match self {
            Track::Wav(w) => w.write(b),
            Track::Flac(w) => w.write(b),
        }
    }
    fn flush_header(&mut self) -> io::Result<()> {
        match self {
            Track::Wav(w) => w.flush_header(),
            Track::Flac(w) => w.flush_header(),
        }
    }
    fn finish(self) -> io::Result<()> {
        match self {
            Track::Wav(w) => w.finish().map(|_| ()),
            Track::Flac(w) => w.finish().map(|_| ()),
        }
    }
}

enum Msg {
    Block(usize, Vec<f32>),
    Stop,
}

pub struct Recorder {
    tx: Sender<Msg>,
    ids: Vec<String>,
    /// Samples still to drop from the start of every track (overdub alignment).
    skip: u64,
    thread: Option<JoinHandle<io::Result<()>>>,
    paths: BTreeMap<String, PathBuf>,
}

impl Recorder {
    /// Record `ids` into `dir` as `<id>.wav`. `skip_samples` drops that many samples from the
    /// start of every track: for an overdub, the round-trip latency of the audio device, since a
    /// performer plays along to what they hear a moment late and the take must be moved earlier.
    pub fn start(dir: &Path, ids: &[&str], rate: u32, skip_samples: u64) -> io::Result<Recorder> {
        Recorder::start_as(dir, ids, rate, skip_samples, Format::WavFloat)
    }

    /// As [`Recorder::start`], choosing how the tracks are stored.
    pub fn start_as(
        dir: &Path,
        ids: &[&str],
        rate: u32,
        skip_samples: u64,
        format: Format,
    ) -> io::Result<Recorder> {
        std::fs::create_dir_all(dir)?;
        let mut writers = vec![];
        let mut paths = BTreeMap::new();
        for id in ids {
            let (ext, track) = match format {
                Format::WavFloat => ("wav", None),
                Format::Flac24 => ("flac", Some(())),
            };
            let p = dir.join(format!("{}.{ext}", sanitise(id)));
            writers.push(if track.is_some() {
                Track::Flac(FlacWriter::create(&p, rate)?)
            } else {
                Track::Wav(WavWriter::create(&p, rate)?)
            });
            paths.insert((*id).to_string(), p);
        }
        let (tx, rx) = mpsc::channel::<Msg>();
        let thread = std::thread::spawn(move || -> io::Result<()> {
            let mut writers: Vec<Track> = writers;
            let mut since = 0u32;
            while let Ok(m) = rx.recv() {
                match m {
                    Msg::Block(i, b) => {
                        writers[i].write(&b)?;
                        since += 1;
                        if since >= 256 {
                            since = 0;
                            for w in &mut writers {
                                w.flush_header()?;
                            }
                        }
                    }
                    Msg::Stop => break,
                }
            }
            for w in writers {
                w.finish()?;
            }
            Ok(())
        });
        Ok(Recorder {
            tx,
            ids: ids.iter().map(|s| s.to_string()).collect(),
            skip: skip_samples,
            thread: Some(thread),
            paths,
        })
    }

    pub fn paths(&self) -> &BTreeMap<String, PathBuf> {
        &self.paths
    }

    /// Give one block for every recorded input (a missing input is recorded as silence, so the
    /// tracks never drift apart).
    pub fn push(&mut self, inputs: &[(&str, &[f32])], frames: usize) {
        let drop = self.skip.min(frames as u64) as usize;
        self.skip -= drop as u64;
        if drop == frames {
            return;
        }
        for (i, id) in self.ids.iter().enumerate() {
            let mut b = vec![0.0f32; frames];
            if let Some((_, x)) = inputs.iter().find(|(n, _)| n == id) {
                let n = x.len().min(frames);
                b[..n].copy_from_slice(&x[..n]);
            }
            b.drain(..drop);
            let _ = self.tx.send(Msg::Block(i, b));
        }
    }

    pub fn stop(mut self) -> io::Result<()> {
        let _ = self.tx.send(Msg::Stop);
        match self.thread.take() {
            Some(t) => t
                .join()
                .unwrap_or_else(|_| Err(io::Error::other("the recorder thread panicked"))),
            None => Ok(()),
        }
    }
}

fn sanitise(id: &str) -> String {
    id.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("studio-rec-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn every_track_has_the_same_length_and_zero_point() {
        let d = dir("align");
        let mut r = Recorder::start(&d, &["mic 1", "mic2"], 8000, 0).unwrap();
        let a: Vec<f32> = (0..100).map(|i| i as f32).collect();
        // mic2 delivers nothing in the first block and half a block in the second.
        r.push(&[("mic 1", &a[..])], 100);
        r.push(&[("mic 1", &a[..]), ("mic2", &a[..50])], 100);
        let paths = r.paths().clone();
        r.stop().unwrap();
        let (_, m1) = crate::wav::read(File::open(&paths["mic 1"]).unwrap()).unwrap();
        let (_, m2) = crate::wav::read(File::open(&paths["mic2"]).unwrap()).unwrap();
        assert_eq!((m1.len(), m2.len()), (200, 200));
        assert_eq!(m1[150], 50.0);
        assert!(m2[..100].iter().all(|&x| x == 0.0));
        assert_eq!(m2[149], 49.0);
        assert_eq!(m2[150], 0.0);
        assert!(paths["mic 1"].ends_with("mic_1.wav"));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn flac_tracks_are_aligned_and_exact() {
        let d = dir("flac");
        let mut r = Recorder::start_as(&d, &["mic 1", "mic2"], 48_000, 0, Format::Flac24).unwrap();
        let a: Vec<f32> = (0..10_000).map(|i| (i as f32 * 0.01).sin() * 0.5).collect();
        for c in a.chunks(1_000) {
            r.push(&[("mic 1", c)], c.len()); // mic2 never delivers: silence, same length
        }
        let paths = r.paths().clone();
        r.stop().unwrap();
        assert!(paths["mic 1"].ends_with("mic_1.flac"));
        let read = |p: &PathBuf| -> Vec<i32> {
            let mut f = claxon::FlacReader::open(p).unwrap();
            f.samples().map(|s| s.unwrap()).collect()
        };
        let (m1, m2) = (read(&paths["mic 1"]), read(&paths["mic2"]));
        assert_eq!((m1.len(), m2.len()), (10_000, 10_000));
        assert!(m2.iter().all(|&s| s == 0));
        for (x, q) in a.iter().zip(&m1) {
            assert_eq!(*q, (x * 8_388_607.0).round() as i32);
        }
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn skip_moves_an_overdub_earlier_by_the_round_trip_latency() {
        let d = dir("skip");
        let mut r = Recorder::start(&d, &["g"], 8000, 130).unwrap();
        let x: Vec<f32> = (0..100).map(|i| i as f32).collect();
        r.push(&[("g", &x)], 100); // all dropped
        r.push(&[("g", &x)], 100); // first 30 dropped
        let p = r.paths()["g"].clone();
        r.stop().unwrap();
        let (_, s) = crate::wav::read(File::open(p).unwrap()).unwrap();
        assert_eq!(s.len(), 70);
        assert_eq!(s[0], 30.0);
        let _ = std::fs::remove_dir_all(d);
    }
}
