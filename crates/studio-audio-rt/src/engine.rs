//! The engine: per-input plugin chains, the mixer, per-bus (master) plugin chains, the program
//! delay and the recorder, run one block at a time.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::Arc;

use studio_audio::mixer::{Bus, Channel, Mixer, Stereo};
use studio_audio::plugin::{Automation, Chain, ChainSpec, PluginHost, Problem};
use studio_audio::track::{AudioSink, TrackFeeder};
use studio_clean::{Ducker, Masker};
use studio_core::scene::Id;

use crate::program_delay::ProgramDelay;
use crate::recorder::Recorder;
use crate::stereo_chain::StereoChain;

/// What one block produced.
pub struct Output {
    /// The program bus after the delay: this goes to the stream and the recording.
    pub program: Stereo,
    /// Every other bus, undelayed: monitoring and talkback.
    pub live: BTreeMap<Id, Stereo>,
}

/// What standby does to the sound: the microphones go quiet and a music bed comes up. The studio
/// scene switch itself is the compositor's.
#[derive(Clone, Debug, PartialEq)]
pub struct StandbyPlan {
    /// Channels to silence (microphones). They fade out over one block.
    pub duck: Vec<Id>,
    /// A channel to bring up (a music player input), at `music_gain_db`.
    pub music_bed: Option<Id>,
    pub music_gain_db: f32,
}

pub struct Engine {
    rate: u32,
    mixer: Mixer,
    program_bus: Id,
    input_chains: BTreeMap<Id, Chain>,
    // A master chain is two instances, one per side, since plugin instances are mono.
    bus_chains: BTreeMap<Id, StereoChain>,
    delay: ProgramDelay,
    recorder: Option<Recorder>,
    problems: Vec<(String, Problem)>,
    standby: Option<Vec<(Id, bool, f32)>>,
    ducking: Option<Ducking>,
    masking: Option<Masking>,
    taps: Vec<Tap>,
    audio_clock: Box<dyn Fn() -> std::time::Instant + Send>,
    sink: Option<Box<dyn ProgramSink>>,
    audio: Option<AudioRecording>,
    /// Samples processed since the engine started: the engine's own clock.
    clock_frames: u64,
}

/// Audio going to recording files: the program mix and the dry inputs, each to its own sink.
struct AudioRecording {
    program: Option<TrackFeeder>,
    isos: BTreeMap<Id, TrackFeeder>,
    /// The instant that is time zero of the recording (shared with the video recorder).
    origin: std::time::Instant,
    /// Time of the first sample of the stream so far, on the recording clock; set by the first
    /// block, moved forward when the device stalls.
    base_us: u64,
    /// Frames since `base_us`.
    frames: u64,
    started: bool,
}

/// How far the wall clock may run ahead of the sample count before the gap counts as a stall
/// (device callbacks come in bursts, so a little jitter is normal).
const STALL_TOLERANCE_US: u64 = 40_000;

/// Where the program (after the delay) goes besides the output device: a virtual audio cable
/// another app records as a microphone, a stream encoder, a file.
pub trait ProgramSink: Send {
    fn push(&mut self, left: &[f32], right: &[f32]);
}

struct Tap {
    channel: Id,
    tx: std::sync::mpsc::SyncSender<Vec<f32>>,
    dropped: Arc<AtomicU64>,
}

/// A listener on one input: the blocks the show hears from it (after its plugin chain), for
/// anything that must not run in the audio callback: speech recognition, voice detection, meters.
/// A listener that falls behind loses blocks (counted), it never makes the audio wait.
pub struct InputTap {
    pub blocks: Receiver<Vec<f32>>,
    pub dropped: Arc<AtomicU64>,
}

struct Ducking {
    music: Id,
    keys: Vec<Id>,
    ducker: Ducker,
    on: bool,
}

struct Masking {
    mics: Vec<Id>,
    masker: Masker,
    on: bool,
}

impl Engine {
    pub fn new(
        sample_rate: u32,
        channels: Vec<Channel>,
        buses: Vec<Bus>,
        program_bus: &str,
    ) -> Self {
        Engine {
            rate: sample_rate,
            mixer: Mixer::new(sample_rate, channels, buses),
            program_bus: program_bus.into(),
            input_chains: BTreeMap::new(),
            bus_chains: BTreeMap::new(),
            delay: ProgramDelay::new(sample_rate),
            recorder: None,
            taps: vec![],
            sink: None,
            audio: None,
            audio_clock: Box::new(std::time::Instant::now),
            clock_frames: 0,
            problems: vec![],
            standby: None,
            ducking: None,
            masking: None,
        }
    }

    pub fn mixer(&mut self) -> &mut Mixer {
        &mut self.mixer
    }

    /// Shared access to the live mixer (for the control surface's read side).
    /// Add a mixer input while running (a paired phone). Refused if the id exists.
    pub fn add_channel(&mut self, channel: Channel) -> Result<(), Channel> {
        self.mixer.add_channel(channel)
    }

    /// Remove an input and everything that hangs off it (its plugin chain, its taps). Returns
    /// whether it was there.
    pub fn remove_channel(&mut self, id: &str) -> bool {
        self.input_chains.remove(id);
        self.taps.retain(|t| t.channel != id);
        self.mixer.remove_channel(id)
    }

    pub fn mixer_ref(&self) -> &Mixer {
        &self.mixer
    }

    pub fn delay(&mut self) -> &mut ProgramDelay {
        &mut self.delay
    }

    /// Plugin problems seen so far as `(where, problem)`, e.g. `("mic1", ...)`. A failed plugin is
    /// bypassed; the show carries on.
    pub fn problems(&self) -> &[(String, Problem)] {
        &self.problems
    }

    pub fn set_input_chain(&mut self, channel: &str, spec: &ChainSpec, host: &mut dyn PluginHost) {
        let chain = Chain::build(spec, host, self.rate);
        self.note(channel, &chain, 0);
        self.mixer.set_latency(channel, chain.latency_samples());
        self.input_chains.insert(channel.into(), chain);
    }

    /// A chain on a bus (the master). Stereo plugins run linked; mono ones run once per side.
    pub fn set_bus_chain(&mut self, bus: &str, spec: &ChainSpec, host: &mut dyn PluginHost) {
        let chain = StereoChain::build(spec, host, self.rate);
        for p in chain.problems() {
            self.problems.push((bus.into(), p.clone()));
        }
        self.bus_chains.insert(bus.into(), chain);
    }

    fn note(&mut self, place: &str, chain: &Chain, from: usize) {
        for p in chain.problems().iter().skip(from) {
            self.problems.push((place.into(), p.clone()));
        }
    }

    /// Bypass a slot of an input chain; its latency stops counting.
    /// The automatable parameters of a plugin on an input channel.
    pub fn parameters(
        &mut self,
        channel: &str,
        slot: usize,
    ) -> Vec<studio_audio::plugin::ParamInfo> {
        self.input_chains
            .get_mut(channel)
            .map(|c| c.parameters(slot))
            .unwrap_or_default()
    }

    /// Move a plugin parameter on an input channel (recorded if automation is being recorded).
    pub fn set_param(&mut self, channel: &str, slot: usize, id: u32, value: f64) {
        if let Some(c) = self.input_chains.get_mut(channel) {
            c.set_param(slot, id, value);
        }
    }

    pub fn start_automation_recording(&mut self, channel: &str) {
        if let Some(c) = self.input_chains.get_mut(channel) {
            c.start_automation_recording();
        }
    }

    pub fn stop_automation_recording(&mut self, channel: &str) -> Automation {
        self.input_chains
            .get_mut(channel)
            .map(|c| c.stop_automation_recording())
            .unwrap_or_default()
    }

    pub fn play_automation(&mut self, channel: &str, automation: Automation) {
        if let Some(c) = self.input_chains.get_mut(channel) {
            c.play_automation(automation);
        }
    }

    /// Open a plugin's own editor in a native window the app made (see `PluginInstance::open_editor`).
    pub fn open_editor(
        &mut self,
        channel: &str,
        slot: usize,
        parent: u64,
    ) -> Result<(u32, u32), studio_audio::plugin::PluginError> {
        match self.input_chains.get_mut(channel) {
            Some(c) => c.open_editor(slot, parent),
            None => Err(studio_audio::plugin::PluginError::Failed(
                "no such channel".into(),
            )),
        }
    }

    pub fn editor_resize_request(&mut self, channel: &str, slot: usize) -> Option<(u32, u32)> {
        self.input_chains
            .get_mut(channel)?
            .editor_resize_request(slot)
    }

    pub fn editor_resized(&mut self, channel: &str, slot: usize, width: u32, height: u32) {
        if let Some(c) = self.input_chains.get_mut(channel) {
            c.editor_resized(slot, width, height);
        }
    }

    /// For an editor in a window the plug-in host made itself (`open_editor` with `u64::MAX`):
    /// show or hide it and place its top-left corner on screen.
    pub fn set_editor_window(&mut self, channel: &str, slot: usize, visible: bool, x: i32, y: i32) {
        if let Some(c) = self.input_chains.get_mut(channel) {
            c.set_editor_window(slot, visible, x, y);
        }
    }

    pub fn close_editor(&mut self, channel: &str, slot: usize) {
        if let Some(c) = self.input_chains.get_mut(channel) {
            c.close_editor(slot);
        }
    }

    pub fn set_input_bypass(&mut self, channel: &str, slot: usize, bypass: bool) {
        if let Some(c) = self.input_chains.get_mut(channel) {
            c.set_bypass(slot, bypass);
            let lat = c.latency_samples();
            self.mixer.set_latency(channel, lat);
        }
    }

    /// Delay of the mix before the program delay: input plugins (compensated) plus the program
    /// bus's own plugins. Delay the video by this too.
    pub fn mix_latency_samples(&self) -> u32 {
        self.mixer.latency_samples()
            + self
                .bus_chains
                .get(&self.program_bus)
                .map_or(0, |c| c.latency_samples())
    }

    /// Go to standby: silence `plan.duck`, raise the music bed. Remembers what it changed so
    /// [`Engine::leave_standby`] puts everything back exactly. Going twice does nothing new.
    pub fn enter_standby(&mut self, plan: &StandbyPlan) {
        if self.standby.is_some() {
            return;
        }
        let mut saved = vec![];
        let ids: Vec<Id> = plan
            .duck
            .iter()
            .cloned()
            .chain(plan.music_bed.clone())
            .collect();
        for id in ids {
            if let Some(c) = self.mixer.channel_mut(&id) {
                saved.push((id.clone(), c.mute, c.gain_db));
            }
        }
        for id in &plan.duck {
            if let Some(c) = self.mixer.channel_mut(id) {
                c.mute = true;
            }
        }
        if let Some(id) = &plan.music_bed {
            if let Some(c) = self.mixer.channel_mut(id) {
                c.mute = false;
                c.gain_db = plan.music_gain_db;
            }
        }
        self.standby = Some(saved);
    }

    pub fn leave_standby(&mut self) {
        if let Some(saved) = self.standby.take() {
            for (id, mute, gain) in saved {
                if let Some(c) = self.mixer.channel_mut(&id) {
                    c.mute = mute;
                    c.gain_db = gain;
                }
            }
        }
    }

    pub fn in_standby(&self) -> bool {
        self.standby.is_some()
    }

    /// Music under speech: `music` is turned down while the `keys` (the microphones) carry speech.
    /// `strength` is the clean-up's 0 to 1 depth control.
    pub fn set_ducking(&mut self, music: &str, keys: &[&str], strength: f32) {
        self.ducking = Some(Ducking {
            music: music.into(),
            keys: keys.iter().map(|k| k.to_string()).collect(),
            ducker: Ducker::new(self.rate as f32, strength),
            on: true,
        });
    }

    pub fn set_ducking_enabled(&mut self, on: bool) {
        if let Some(d) = &mut self.ducking {
            d.on = on;
        }
    }

    /// How far the music is currently turned down, in dB (0 when not ducking).
    pub fn ducking_reduction_db(&self) -> f32 {
        self.ducking
            .as_ref()
            .map_or(0.0, |d| d.ducker.reduction_db())
    }

    /// Mic-to-mic masking control: when several of `mics` are live, the dominant voice stays clear.
    pub fn set_masking(&mut self, mics: &[&str], strength: f32) {
        self.masking = Some(Masking {
            mics: mics.iter().map(|m| m.to_string()).collect(),
            masker: Masker::new(self.rate as f32, mics.len(), strength),
            on: true,
        });
    }

    pub fn set_masking_enabled(&mut self, on: bool) {
        if let Some(m) = &mut self.masking {
            m.on = on;
        }
    }

    /// Listen to `channel` after its plugin chain. `depth` blocks may wait for the listener.
    pub fn tap_input(&mut self, channel: &str, depth: usize) -> InputTap {
        let (tx, rx) = std::sync::mpsc::sync_channel(depth.max(1));
        let dropped = Arc::new(AtomicU64::new(0));
        self.taps.push(Tap {
            channel: channel.to_string(),
            tx,
            dropped: dropped.clone(),
        });
        InputTap {
            blocks: rx,
            dropped,
        }
    }

    /// Send a copy of the program to `sink` as it is produced (replaces the previous sink).
    pub fn set_program_sink(&mut self, sink: Box<dyn ProgramSink>) {
        self.sink = Some(sink);
    }

    pub fn clear_program_sink(&mut self) {
        self.sink = None;
    }

    /// Start sending audio to recording files: the program mix (taken before the program delay,
    /// so it matches the live picture that is recorded) and each input dry, to its own sink.
    ///
    /// `origin` is time zero of the recording: the one instant the video recorder also counts
    /// from. The first block is placed at its distance from `origin` (the files start with
    /// silence up to it), and after that blocks follow by sample count, so the audio does not
    /// drift against the picture; if the device stalls and the wall clock runs ahead of the
    /// samples, the gap is filled with silence. Blocks reach the sinks gap-free and in order (see
    /// `studio_audio::track`).
    pub fn start_audio_recording(
        &mut self,
        program: Option<Box<dyn AudioSink>>,
        isos: BTreeMap<Id, Box<dyn AudioSink>>,
        origin: std::time::Instant,
    ) {
        let rate = self.rate;
        self.audio = Some(AudioRecording {
            program: program.map(|s| TrackFeeder::new(s, rate, 2)),
            isos: isos
                .into_iter()
                .map(|(id, s)| (id, TrackFeeder::new(s, rate, 1)))
                .collect(),
            origin,
            base_us: 0,
            frames: 0,
            started: false,
        });
    }

    /// Where "now" comes from for placing audio against the recording origin (the wall clock by
    /// default; tests and hosts with their own clock can replace it).
    pub fn set_audio_clock(&mut self, clock: impl Fn() -> std::time::Instant + Send + 'static) {
        self.audio_clock = Box::new(clock);
    }

    /// Stop audio recording and finish every file, padded to the same length. Returns the frames
    /// written to each file, the program under the id `"program"`.
    pub fn stop_audio_recording(&mut self) -> Result<BTreeMap<String, u64>, String> {
        let Some(a) = self.audio.take() else {
            return Ok(BTreeMap::new());
        };
        // The files end where the recording ends: now, which the video's stop also is. A quiet
        // end (no blocks for a while) is padded with silence; the audio never ends later.
        let wall = (self.audio_clock)()
            .saturating_duration_since(a.origin)
            .as_micros() as u64;
        let by_samples = a.base_us + a.frames * 1_000_000 / self.rate.max(1) as u64;
        let end_us = if a.started {
            wall.max(by_samples.min(wall + STALL_TOLERANCE_US))
        } else {
            wall
        };
        let mut out = BTreeMap::new();
        if let Some(p) = a.program {
            out.insert("program".to_string(), p.finish(end_us)?);
        }
        for (id, f) in a.isos {
            out.insert(id, f.finish(end_us)?);
        }
        Ok(out)
    }

    pub fn audio_recording(&self) -> bool {
        self.audio.is_some()
    }

    pub fn start_recording(&mut self, r: Recorder) {
        self.recorder = Some(r);
    }

    pub fn stop_recording(&mut self) -> std::io::Result<()> {
        match self.recorder.take() {
            Some(r) => r.stop(),
            None => Ok(()),
        }
    }

    pub fn recording(&self) -> bool {
        self.recorder.is_some()
    }

    pub fn process(&mut self, inputs: &[(&str, &[f32])], frames: usize) -> Output {
        self.process_inner(None, inputs, frames)
    }

    /// As [`process`](Self::process), with the time of this block's first sample on the recording
    /// clock (microseconds since audio recording started). A device that stalled leaves a gap the
    /// recorded files fill with silence; a block that arrives late is trimmed. Without it the
    /// engine counts its own samples.
    pub fn process_at(
        &mut self,
        recording_us: u64,
        inputs: &[(&str, &[f32])],
        frames: usize,
    ) -> Output {
        self.process_inner(Some(recording_us), inputs, frames)
    }

    fn process_inner(
        &mut self,
        recording_us: Option<u64>,
        inputs: &[(&str, &[f32])],
        frames: usize,
    ) -> Output {
        let rate = self.rate.max(1) as u64;
        let now = (self.audio_clock)();
        let mut skip_recording = false;
        let block_us = match &mut self.audio {
            None => 0,
            Some(a) => {
                let wall = now.saturating_duration_since(a.origin).as_micros() as u64;
                if let Some(us) = recording_us {
                    // the caller knows the time: take it, and keep the sample count in step
                    if !a.started {
                        a.started = true;
                        a.base_us = us;
                        a.frames = 0;
                    } else if us > a.base_us + a.frames * 1_000_000 / rate {
                        a.base_us = us;
                        a.frames = 0;
                    }
                } else if !a.started {
                    a.started = true;
                    a.base_us = wall;
                    a.frames = 0;
                } else {
                    let by_samples = a.base_us + a.frames * 1_000_000 / rate;
                    if wall > by_samples + STALL_TOLERANCE_US {
                        // the device stalled: the samples resume at the wall clock
                        a.base_us = wall;
                        a.frames = 0;
                    } else if by_samples > wall + STALL_TOLERANCE_US {
                        // blocks are arriving faster than real time (a host catching up on a
                        // backlog): this one is stale audio from before its time slot. Keep it
                        // out of the files; otherwise the sound would run ahead of the picture
                        // for good.
                        skip_recording = true;
                    }
                }
                let t = a.base_us + a.frames * 1_000_000 / rate;
                if !skip_recording {
                    a.frames += frames as u64;
                }
                t
            }
        };
        self.clock_frames += frames as u64;
        if let Some(a) = self.audio.as_mut().filter(|_| !skip_recording) {
            for (id, x) in inputs {
                if let Some(f) = a.isos.get_mut(*id) {
                    let mut b = vec![0.0f32; frames];
                    let n = x.len().min(frames);
                    b[..n].copy_from_slice(&x[..n]);
                    f.push(block_us, &b);
                }
            }
        }
        if let Some(r) = &mut self.recorder {
            r.push(inputs, frames); // dry
        }
        let mut processed: Vec<(&str, Vec<f32>)> = vec![];
        for (id, x) in inputs {
            let mut b = vec![0.0f32; frames];
            let n = x.len().min(frames);
            b[..n].copy_from_slice(&x[..n]);
            if let Some(c) = self.input_chains.get_mut(*id) {
                let before = c.problems().len();
                c.process(&mut b);
                let new: Vec<Problem> = c.problems()[before..].to_vec();
                for p in new {
                    self.problems.push(((*id).to_string(), p));
                }
                // a dropped plugin stops adding latency
                let lat = c.latency_samples();
                self.mixer.set_latency(id, lat);
            }
            for t in self.taps.iter().filter(|t| t.channel == *id) {
                if t.tx.try_send(b.clone()).is_err() {
                    t.dropped.fetch_add(1, Ordering::Relaxed);
                }
            }
            processed.push((id, b));
        }
        if let Some(m) = &mut self.masking {
            let idx: Vec<Option<usize>> = m
                .mics
                .iter()
                .map(|id| processed.iter().position(|(p, _)| p == id))
                .collect();
            if idx.iter().all(|i| i.is_some()) {
                let mut feeds: Vec<Vec<f32>> = idx
                    .iter()
                    .map(|i| processed[i.unwrap()].1.clone())
                    .collect();
                let mut refs: Vec<&mut [f32]> =
                    feeds.iter_mut().map(|f| f.as_mut_slice()).collect();
                m.masker.process(&mut refs, m.on);
                for (i, f) in idx.iter().zip(feeds) {
                    processed[i.unwrap()].1 = f;
                }
            }
        }
        if let Some(d) = &mut self.ducking {
            let mut key = vec![0.0f32; frames];
            for (id, b) in &processed {
                if d.keys.iter().any(|k| k == id) {
                    key.iter_mut().zip(b).for_each(|(k, s)| *k += s);
                }
            }
            if let Some((_, music)) = processed.iter_mut().find(|(id, _)| *id == d.music) {
                d.ducker.process(music, &key, d.on);
            }
        }
        let refs: Vec<(&str, &[f32])> = processed.iter().map(|(i, b)| (*i, b.as_slice())).collect();
        let mut buses = self.mixer.process(&refs, frames);
        for (id, out) in buses.iter_mut() {
            if let Some(c) = self.bus_chains.get_mut(id) {
                let before = c.problems().len();
                c.process(&mut out.l, &mut out.r);
                let new: Vec<Problem> = c.problems()[before..].to_vec();
                for p in new {
                    self.problems.push((id.clone(), p));
                }
            }
        }
        let mut program = buses.remove(&self.program_bus).unwrap_or_default();
        if let Some(f) = self
            .audio
            .as_mut()
            .filter(|_| !skip_recording)
            .and_then(|a| a.program.as_mut())
        {
            // before the delay: this is the sound that goes with the live picture
            let mut lr = Vec::with_capacity(frames * 2);
            for (l, r) in program.l.iter().zip(&program.r) {
                lr.push(*l);
                lr.push(*r);
            }
            f.push(block_us, &lr);
        }
        self.delay.process(&mut program.l, &mut program.r);
        if let Some(s) = &mut self.sink {
            s.push(&program.l, &program.r);
        }
        Output {
            program,
            live: buses,
        }
    }
}
