//! The device-independent core of a duplex audio run: what an output callback does each block.
//! It owns the engine (no mutex), takes input from a lock-free ring, and applies control commands
//! sent from other threads between blocks. Because nothing in it waits on another thread, the
//! callback cannot be stalled by the control side; the cpal glue in `device` only moves samples.
//! (The engine still allocates small buffers per block; that is not a lock, and is the next thing
//! to remove.)

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::Duration;

use crate::engine::Engine;
use crate::ring::Consumer;

/// Most control commands applied in one block.
pub const MAX_COMMANDS_PER_BLOCK: usize = 32;

pub type Command = Box<dyn FnOnce(&mut Engine) + Send>;

/// Counters the callback keeps and anyone can read.
#[derive(Default)]
pub struct Stats {
    /// Blocks where the input had fewer samples than the output needed (filled with silence).
    pub underruns: AtomicU64,
    /// Samples discarded because input ran ahead of output.
    pub skipped: AtomicU64,
    pub blocks: AtomicU64,
}

/// The control side: change the engine while it runs.
#[derive(Clone)]
pub struct Control {
    tx: Sender<Command>,
}

impl Control {
    /// Run `f` on the engine before the next block. Never waits.
    pub fn send(&self, f: impl FnOnce(&mut Engine) + Send + 'static) {
        let _ = self.tx.send(Box::new(f));
    }

    /// Run `f` on the engine and wait (up to `timeout`) for its answer.
    pub fn ask<T: Send + 'static>(
        &self,
        timeout: Duration,
        f: impl FnOnce(&mut Engine) -> T + Send + 'static,
    ) -> Option<T> {
        let (tx, rx) = mpsc::channel();
        self.send(move |e| {
            let _ = tx.send(f(e));
        });
        rx.recv_timeout(timeout).ok()
    }
}

/// One input device: the ids of its channels in order (`""` skips one), how many interleaved
/// channels it delivers, and the ring its callback writes into.
pub struct InputPort {
    pub ids: Vec<String>,
    pub channels: usize,
    pub ring: Consumer,
}

pub struct DuplexCore {
    engine: Engine,
    ports: Vec<InputPort>,
    commands: Receiver<Command>,
    stats: Arc<Stats>,
    chans: Vec<Vec<f32>>,
    scratch: Vec<f32>,
}

impl DuplexCore {
    /// One input device (or none). `ids` name its channels in order (`""` skips one);
    /// `in_channels` is how many interleaved channels it delivers into `input`.
    pub fn new(
        engine: Engine,
        ids: Vec<String>,
        in_channels: usize,
        input: Option<Consumer>,
    ) -> (DuplexCore, Control, Arc<Stats>) {
        let ports = input
            .filter(|_| in_channels > 0)
            .map(|ring| InputPort {
                ids,
                channels: in_channels,
                ring,
            })
            .into_iter()
            .collect();
        DuplexCore::with_ports(engine, ports)
    }

    /// Any number of input devices (a microphone, a camera's own microphone, a mixer's USB feed).
    pub fn with_ports(engine: Engine, ports: Vec<InputPort>) -> (DuplexCore, Control, Arc<Stats>) {
        let (tx, commands) = mpsc::channel();
        let stats = Arc::new(Stats::default());
        (
            DuplexCore {
                engine,
                ports,
                commands,
                stats: stats.clone(),
                chans: vec![],
                scratch: vec![],
            },
            Control { tx },
            stats,
        )
    }

    /// Fill one interleaved output block.
    pub fn fill(&mut self, out: &mut [f32], out_channels: usize) {
        // a bounded number per block, so a flood of commands cannot make a block late
        for _ in 0..MAX_COMMANDS_PER_BLOCK {
            match self.commands.try_recv() {
                Ok(c) => c(&mut self.engine),
                Err(_) => break,
            }
        }
        let frames = out.len() / out_channels.max(1);
        let total: usize = self.ports.iter().map(|p| p.ids.len()).sum();
        self.chans.resize_with(total, Vec::new);
        for c in &mut self.chans {
            c.clear();
            c.resize(frames, 0.0);
        }
        let mut first = 0usize;
        for port in &self.ports {
            let want = frames * port.channels;
            // keep the backlog short: if input ran ahead of output, drop the oldest audio
            let ahead = port.ring.len().saturating_sub(want * 4);
            if ahead > 0 {
                port.ring.skip(ahead);
                self.stats
                    .skipped
                    .fetch_add(ahead as u64, Ordering::Relaxed);
            }
            self.scratch.clear();
            self.scratch.resize(want, 0.0);
            let got = port.ring.pop(&mut self.scratch);
            if got < want {
                self.stats.underruns.fetch_add(1, Ordering::Relaxed);
            }
            for f in 0..frames {
                for c in 0..port.ids.len().min(port.channels) {
                    self.chans[first + c][f] = self.scratch[f * port.channels + c];
                }
            }
            first += port.ids.len();
        }
        let ids: Vec<&String> = self.ports.iter().flat_map(|p| p.ids.iter()).collect();
        let inputs: Vec<(&str, &[f32])> = ids
            .iter()
            .zip(&self.chans)
            .filter(|(id, _)| !id.is_empty())
            .map(|(id, c)| (id.as_str(), c.as_slice()))
            .collect();
        let o = self.engine.process(&inputs, frames);
        for f in 0..frames {
            for c in 0..out_channels {
                out[f * out_channels + c] = match c {
                    0 => o.program.l[f],
                    1 => o.program.r[f],
                    _ => 0.0,
                };
            }
        }
        self.stats.blocks.fetch_add(1, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ring::ring;
    use studio_audio::mixer::{Bus, Channel};

    fn engine() -> Engine {
        let mut e = Engine::new(
            48_000,
            vec![Channel::new("mic", "Mic", "pgm")],
            vec![Bus::new("pgm", "Program")],
            "pgm",
        );
        e.mixer().bus_mut("pgm").unwrap().soft_clip_knee = None;
        e
    }

    /// The output callback runs while other threads feed input and hammer it with control
    /// commands. Input is a ramp; the program must carry every sample in order (no gaps, no
    /// repeats) and nothing may wait: all blocks complete, no underruns.
    #[test]
    fn the_callback_is_never_held_up_by_input_or_control_threads() {
        let (p, c) = ring(1 << 16);
        let (mut core, ctl, stats) = DuplexCore::new(engine(), vec!["mic".into()], 1, Some(c));
        let blocks = 2_000usize;
        let frames = 128usize;
        let total = blocks * frames;
        // pre-fill so the producer is ahead of the consumer, as a real device is
        let ramp =
            |a: usize, b: usize| -> Vec<f32> { (a..b).map(|i| i as f32 / 400_000.0).collect() };
        assert_eq!(p.push(&ramp(0, 3 * frames)), 3 * frames);
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let produced = Arc::new(AtomicU64::new(3 * frames as u64));
        let consumed = Arc::new(AtomicU64::new(0));
        let feeder = {
            let stop = stop.clone();
            let produced = produced.clone();
            let consumed = consumed.clone();
            std::thread::spawn(move || {
                let mut sent = 3 * frames;
                while sent < total && !stop.load(Ordering::Relaxed) {
                    // a device delivers at the pace it is played: never run far ahead
                    if sent as u64 > consumed.load(Ordering::Acquire) + 3 * frames as u64 {
                        std::thread::yield_now();
                        continue;
                    }
                    let n = (total - sent).min(frames);
                    let w = p.push(&ramp(sent, sent + n));
                    sent += w;
                    produced.store(sent as u64, Ordering::Release);
                    if w == 0 {
                        std::thread::yield_now();
                    }
                }
            })
        };
        let hammers: Vec<_> = (0..4)
            .map(|_| {
                let ctl = ctl.clone();
                let stop = stop.clone();
                std::thread::spawn(move || {
                    while !stop.load(Ordering::Relaxed) {
                        ctl.send(|e| {
                            e.mixer().channel_mut("mic").unwrap().gain_db = 0.0;
                        });
                        std::thread::yield_now();
                    }
                })
            })
            .collect();
        let mut heard = Vec::with_capacity(total);
        let mut out = vec![0.0f32; frames * 2];
        let mut done = 0usize;
        let mut slowest = Duration::ZERO;
        let t0 = std::time::Instant::now();
        while done < blocks && t0.elapsed() < Duration::from_secs(20) {
            // the hardware clock: a block is asked for only once a whole block has arrived
            while produced.load(Ordering::Acquire) < ((done + 1) * frames) as u64
                && t0.elapsed() < Duration::from_secs(20)
            {
                std::thread::yield_now();
            }
            let started = std::time::Instant::now();
            core.fill(&mut out, 2);
            slowest = slowest.max(started.elapsed());
            heard.extend(out.chunks(2).map(|f| f[0]));
            done += 1;
            consumed.store((done * frames) as u64, Ordering::Release);
        }
        stop.store(true, Ordering::Relaxed);
        feeder.join().unwrap();
        for h in hammers {
            h.join().unwrap();
        }
        assert_eq!(done, blocks, "every block completed");
        assert!(
            slowest < Duration::from_millis(250),
            "a block took {slowest:?} with four threads sending commands"
        );
        assert_eq!(stats.underruns.load(Ordering::Relaxed), 0, "no xruns");
        assert_eq!(stats.skipped.load(Ordering::Relaxed), 0);
        // (the mixer fades a channel in over its first moments; compare once it has settled)
        for (i, v) in heard.iter().enumerate().skip(4 * frames) {
            // a centred mono input is 3 dB down in a stereo program (pan law)
            assert!(
                (v - i as f32 / 400_000.0 * std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-5,
                "sample {i}: {v}"
            );
        }
    }

    #[test]
    fn commands_run_between_blocks_and_answers_come_back() {
        let (mut core, ctl, _) = DuplexCore::new(engine(), vec![], 0, None);
        let t = std::thread::spawn(move || ctl.ask(Duration::from_secs(5), |e| e.in_standby()));
        let mut out = vec![0.0f32; 256];
        for _ in 0..2_000 {
            core.fill(&mut out, 2);
            std::thread::sleep(Duration::from_micros(200));
            if t.is_finished() {
                break;
            }
        }
        assert_eq!(t.join().unwrap(), Some(false));
    }

    #[test]
    fn several_input_devices_feed_their_own_channels() {
        let mut e = Engine::new(
            48_000,
            vec![
                Channel::new("mic", "Mic", "pgm"),
                Channel::new("cam", "Camera", "pgm"),
            ],
            vec![Bus::new("pgm", "Program")],
            "pgm",
        );
        e.mixer().bus_mut("pgm").unwrap().soft_clip_knee = None;
        let (p1, c1) = ring(1 << 14);
        let (p2, c2) = ring(1 << 14);
        let (mut core, _ctl, stats) = DuplexCore::with_ports(
            e,
            vec![
                InputPort {
                    ids: vec!["mic".into()],
                    channels: 1,
                    ring: c1,
                },
                // a camera's own microphone: stereo device, only the left channel is used
                InputPort {
                    ids: vec!["cam".into(), String::new()],
                    channels: 2,
                    ring: c2,
                },
            ],
        );
        let mut out = vec![0.0f32; 256];
        let mut last = 0.0;
        for _ in 0..400 {
            p1.push(&[0.5; 128]);
            let mut cam = vec![0.25f32; 256];
            cam.iter_mut().skip(1).step_by(2).for_each(|v| *v = 0.9); // the unused right side
            p2.push(&cam);
            core.fill(&mut out, 2);
            last = out[200];
        }
        // both inputs are in the program: (0.5 + 0.25) at the centre pan law, the 0.9 never heard
        let want = 0.75 * std::f32::consts::FRAC_1_SQRT_2;
        assert!((last - want).abs() < 0.01, "{last} vs {want}");
        assert_eq!(stats.underruns.load(Ordering::Relaxed), 0);
    }
}
