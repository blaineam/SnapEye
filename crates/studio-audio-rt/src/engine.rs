//! The engine: per-input plugin chains, the mixer, per-bus (master) plugin chains, the program
//! delay and the recorder, run one block at a time.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::Arc;

use studio_audio::clip::{ClipAudioSource, ClipPlayer};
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
    /// Set for the length of one `process_follow` call.
    follow: bool,
    follow_behind_us: u64,
    clips: BTreeMap<Id, ClipEntry>,
    clip_duck: Option<ClipDuck>,
    sink: Option<Box<dyn ProgramSink>>,
    audio: Option<AudioRecording>,
    /// Samples processed since the engine started: the engine's own clock.
    clock_frames: u64,
}

/// A video file's sound playing as two linked mixer inputs: `id` (left) and `id#r` (right).
struct ClipEntry {
    player: ClipPlayer,
}

/// Turns the microphones down while a clip is audible.
struct ClipDuck {
    mics: Vec<Id>,
    depth_db: f32,
    on: bool,
    /// Current gain, linear (1 = not ducking).
    gain: f32,
}

/// What a clip is doing, for the control surface.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipState {
    pub playing: bool,
    pub position_us: u64,
    pub duration_us: u64,
    pub volume_db: f32,
    pub muted: bool,
    /// Peak level of the clip's two sides in dBFS (about -100 when silent).
    pub level_db: f32,
    /// Times the decoder could not keep up.
    pub underruns: u64,
}

/// What the show says a clip is doing (from `Studio::clip_audio`): the audio follows it.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipFollow {
    pub id: String,
    pub playing: bool,
    pub position_us: u64,
    /// The clip's own volume, 0 to 1.
    pub volume: f32,
}

/// How far the audio may stray from the show's clip clock before it is moved back (a crossfaded
/// seek). Smaller differences are the two clocks' ordinary jitter.
pub const CLIP_FOLLOW_TOLERANCE_US: u64 = 40_000;

/// Name of the right-hand mixer input of a clip.
pub fn clip_right(id: &str) -> String {
    format!("{id}#r")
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
            follow: false,
            follow_behind_us: 0,
            clips: BTreeMap::new(),
            clip_duck: None,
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

    /// Add a video file's sound as a mixer input pair, `id` (left) and `id#r` (right), on the
    /// program bus. It makes no sound until played. Refused if the id is taken.
    pub fn add_clip(
        &mut self,
        id: &str,
        name: &str,
        source: Box<dyn ClipAudioSource>,
    ) -> Result<(), String> {
        let right = clip_right(id);
        if self.clips.contains_key(id) || self.mixer.channels().any(|c| c.id == id || c.id == right)
        {
            return Err(format!("there is already an input called {id}"));
        }
        let mut l = Channel::new(id, name, &self.program_bus);
        l.pan = -1.0;
        let mut r = Channel::new(&right, name, &self.program_bus);
        r.pan = 1.0;
        let _ = self.mixer.add_channel(l);
        let _ = self.mixer.add_channel(r);
        self.clips.insert(
            id.to_string(),
            ClipEntry {
                player: ClipPlayer::new(source, self.rate),
            },
        );
        Ok(())
    }

    pub fn remove_clip(&mut self, id: &str) -> bool {
        let had = self.clips.remove(id).is_some();
        if had {
            self.remove_channel(id);
            self.remove_channel(&clip_right(id));
        }
        had
    }

    /// Put a plugin chain (leveller, EQ) on a clip: one instance per side.
    pub fn set_clip_chain(&mut self, id: &str, spec: &ChainSpec, host: &mut dyn PluginHost) {
        if self.clips.contains_key(id) {
            self.set_input_chain(id, spec, host);
            self.set_input_chain(&clip_right(id), spec, host);
        }
    }

    pub fn clip_play(&mut self, id: &str) {
        if let Some(c) = self.clips.get_mut(id) {
            c.player.play();
        }
    }

    pub fn clip_pause(&mut self, id: &str) {
        if let Some(c) = self.clips.get_mut(id) {
            c.player.pause();
        }
    }

    pub fn clip_stop(&mut self, id: &str) {
        if let Some(c) = self.clips.get_mut(id) {
            c.player.stop();
        }
    }

    pub fn clip_seek_us(&mut self, id: &str, us: u64) {
        if let Some(c) = self.clips.get_mut(id) {
            let f = c.player.us_to_frames(us);
            c.player.seek(f);
        }
    }

    /// Loop between two times in the clip, or `None` to play through.
    pub fn clip_set_loop_us(&mut self, id: &str, region: Option<(u64, u64)>) {
        if let Some(c) = self.clips.get_mut(id) {
            let r = region.map(|(a, b)| (c.player.us_to_frames(a), c.player.us_to_frames(b)));
            c.player.set_loop(r);
        }
    }

    /// Move the clip's sound later (positive) or earlier (negative) against its picture.
    pub fn clip_set_trim_ms(&mut self, id: &str, ms: i32) {
        if let Some(c) = self.clips.get_mut(id) {
            let f = ms as i64 * c.player.rate() as i64 / 1000;
            c.player.set_trim_frames(f);
        }
    }

    /// The clip's volume (the mixer's own fader, so changes are smoothed).
    pub fn clip_set_volume_db(&mut self, id: &str, db: f32) {
        if !self.clips.contains_key(id) {
            return;
        }
        for n in [id.to_string(), clip_right(id)] {
            if let Some(c) = self.mixer.channel_mut(&n) {
                c.gain_db = db;
            }
        }
    }

    pub fn clip_set_mute(&mut self, id: &str, mute: bool) {
        if !self.clips.contains_key(id) {
            return;
        }
        for n in [id.to_string(), clip_right(id)] {
            if let Some(c) = self.mixer.channel_mut(&n) {
                c.mute = mute;
            }
        }
    }

    /// Make the clips' sound follow the show: call every tick with what `Studio::clip_audio`
    /// lists. Clips the show does not list are stopped (silence); a listed clip plays or pauses as
    /// told and is moved (with a short crossfade) when its position is more than
    /// [`CLIP_FOLLOW_TOLERANCE_US`] from the show's, which also covers seeks and loop wraps.
    /// Clips the engine has no decoder for are ignored: `add_clip` them first.
    pub fn follow_clips(&mut self, wanted: &[ClipFollow]) {
        for (id, c) in self.clips.iter_mut() {
            let Some(w) = wanted.iter().find(|w| &w.id == id) else {
                c.player.pause();
                continue;
            };
            c.player.set_volume(w.volume);
            let t = c.player.transport();
            let want = c.player.us_to_frames(w.position_us);
            let tol = c.player.us_to_frames(CLIP_FOLLOW_TOLERANCE_US);
            let off = t.position_frames.abs_diff(want);
            if w.playing {
                if !t.playing {
                    c.player.seek(want);
                    c.player.play();
                } else if off > tol {
                    c.player.seek(want);
                }
            } else {
                if t.playing {
                    c.player.pause();
                }
                if off > 1 {
                    c.player.seek(want);
                }
            }
        }
    }

    pub fn clip_state(&self, id: &str) -> Option<ClipState> {
        let c = self.clips.get(id)?;
        let t = c.player.transport();
        let rate = c.player.rate().max(1) as u64;
        let ch = self.mixer.channels().find(|ch| ch.id == id)?;
        let level = [id.to_string(), clip_right(id)]
            .iter()
            .filter_map(|n| self.mixer.channel_levels(n))
            .map(|l| l.peak_db)
            .fold(-100.0f32, f32::max);
        Some(ClipState {
            playing: t.playing,
            position_us: (t.position_frames as u128 * 1_000_000 / rate as u128) as u64,
            duration_us: (t.duration_frames as u128 * 1_000_000 / rate as u128)
                .min(u64::MAX as u128) as u64,
            volume_db: ch.gain_db,
            muted: ch.mute,
            level_db: level,
            underruns: c.player.underruns,
        })
    }

    /// Turn `mics` down by `depth_db` while any clip is audible (and back up when it ends).
    pub fn set_clip_ducking(&mut self, mics: &[&str], depth_db: f32) {
        self.clip_duck = Some(ClipDuck {
            mics: mics.iter().map(|m| m.to_string()).collect(),
            depth_db: depth_db.abs(),
            on: true,
            gain: 1.0,
        });
    }

    pub fn set_clip_ducking_enabled(&mut self, on: bool) {
        if let Some(d) = &mut self.clip_duck {
            d.on = on;
        }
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

    /// As [`process`](Self::process), for a host that runs the mixer on its own show clock and catches up when a turn is late.
    /// Once the recording has begun, a block is placed straight after the one before it, whatever the wall clock says: a late
    /// turn's backlog of blocks is all recorded, in order, and none is taken for stale audio or answered with a silent gap. The
    /// host owns the timeline (its blocks are counted off the show clock, the same clock the pictures use); where it gives
    /// blocks up on purpose it says so with [`skip_audio_frames`](Self::skip_audio_frames).
    ///
    /// `behind_frames` is how far the show clock is ahead of this block's first sample (the backlog still owed, this block
    /// included, in sample frames): the very first block of a recording is placed that far before the wall clock, so the sound
    /// starts where it belongs on the recording clock, not a late turn later.
    pub fn process_follow(
        &mut self,
        inputs: &[(&str, &[f32])],
        frames: usize,
        behind_frames: u64,
    ) -> Output {
        self.follow = true;
        self.follow_behind_us = behind_frames * 1_000_000 / self.rate.max(1) as u64;
        let out = self.process_inner(None, inputs, frames);
        self.follow = false;
        out
    }

    /// The host gave up `frames` sample frames of the show clock (it was too far behind to mix them): the recording's files
    /// skip the same span, as an honest, counted gap rather than a drift between sound and picture.
    pub fn skip_audio_frames(&mut self, frames: u64) {
        let rate = self.rate.max(1) as u64;
        if let Some(a) = self.audio.as_mut().filter(|a| a.started) {
            a.base_us += frames * 1_000_000 / rate;
        }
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
                    a.base_us = if self.follow {
                        wall.saturating_sub(self.follow_behind_us)
                    } else {
                        wall
                    };
                    a.frames = 0;
                } else if self.follow {
                    // the host's own clock places the blocks: straight after the last one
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
        // Clips: their sound is rendered here (the transport counts samples) and joins the
        // inputs as a left and a right channel.
        let mut clip_names: Vec<String> = vec![];
        let mut clip_blocks: Vec<Vec<f32>> = vec![];
        let mut clip_key = vec![0.0f32; frames];
        let mut clip_audible = false;
        for (id, c) in self.clips.iter_mut() {
            let st = c.player.render(frames);
            let (mut l, mut r) = (vec![0.0f32; frames], vec![0.0f32; frames]);
            for f in 0..frames {
                l[f] = st[f * 2];
                r[f] = st[f * 2 + 1];
            }
            let muted = self.mixer.channels().any(|ch| ch.id == *id && ch.mute);
            let peak = l.iter().chain(&r).fold(0.0f32, |m, v| m.max(v.abs()));
            if !muted && peak > 0.002 {
                clip_audible = true;
                for f in 0..frames {
                    clip_key[f] += (l[f] + r[f]) * 0.5;
                }
            }
            clip_names.push(id.clone());
            clip_blocks.push(l);
            clip_names.push(clip_right(id));
            clip_blocks.push(r);
        }
        let merged: Vec<(&str, &[f32])> = inputs
            .iter()
            .copied()
            .chain(
                clip_names
                    .iter()
                    .zip(&clip_blocks)
                    .map(|(n, b)| (n.as_str(), b.as_slice())),
            )
            .collect();
        let inputs = &merged[..];
        if let Some(a) = self.audio.as_mut().filter(|_| !skip_recording) {
            // a clip's own recording file carries its two sides mixed to mono
            for (id, c) in &self.clips {
                if let Some(f) = a.isos.get_mut(id) {
                    let _ = c;
                    let mut mono = vec![0.0f32; frames];
                    for (n, b) in clip_names.iter().zip(&clip_blocks) {
                        if n == id || *n == clip_right(id) {
                            mono.iter_mut().zip(b).for_each(|(m, v)| *m += v * 0.5);
                        }
                    }
                    f.push(block_us, &mono);
                }
            }
            for (id, x) in inputs {
                if self.clips.contains_key(*id) {
                    continue;
                }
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
        if let Some(d) = &mut self.clip_duck {
            let target = if d.on && clip_audible {
                10f32.powf(-d.depth_db / 20.0)
            } else {
                1.0
            };
            // 20 ms down, 400 ms back up
            let (down, up) = (
                1.0 - (-1.0 / (0.02 * self.rate as f32)).exp(),
                1.0 - (-1.0 / (0.4 * self.rate as f32)).exp(),
            );
            for f in 0..frames {
                let k = if target < d.gain { down } else { up };
                d.gain += (target - d.gain) * k;
                for (id, b) in processed.iter_mut() {
                    if d.mics.iter().any(|m| m == id) {
                        b[f] *= d.gain;
                    }
                }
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
