//! The engine: per-input plugin chains, the mixer, per-bus (master) plugin chains, the program
//! delay and the recorder, run one block at a time.

use std::collections::BTreeMap;

use studio_audio::mixer::{Bus, Channel, Mixer, Stereo};
use studio_audio::plugin::{Chain, ChainSpec, PluginHost, Problem};
use studio_core::scene::Id;

use crate::program_delay::ProgramDelay;
use crate::recorder::Recorder;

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
    bus_chains: BTreeMap<Id, (Chain, Chain)>,
    delay: ProgramDelay,
    recorder: Option<Recorder>,
    problems: Vec<(String, Problem)>,
    standby: Option<Vec<(Id, bool, f32)>>,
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
            problems: vec![],
            standby: None,
        }
    }

    pub fn mixer(&mut self) -> &mut Mixer {
        &mut self.mixer
    }

    /// Shared access to the live mixer (for the control surface's read side).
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

    pub fn set_bus_chain(&mut self, bus: &str, spec: &ChainSpec, host: &mut dyn PluginHost) {
        let l = Chain::build(spec, host, self.rate);
        let r = Chain::build(spec, host, self.rate);
        self.note(bus, &l, 0);
        self.bus_chains.insert(bus.into(), (l, r));
    }

    fn note(&mut self, place: &str, chain: &Chain, from: usize) {
        for p in chain.problems().iter().skip(from) {
            self.problems.push((place.into(), p.clone()));
        }
    }

    /// Bypass a slot of an input chain; its latency stops counting.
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
                .map_or(0, |(l, _)| l.latency_samples())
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
            processed.push((id, b));
        }
        let refs: Vec<(&str, &[f32])> = processed.iter().map(|(i, b)| (*i, b.as_slice())).collect();
        let mut buses = self.mixer.process(&refs, frames);
        for (id, out) in buses.iter_mut() {
            if let Some((l, r)) = self.bus_chains.get_mut(id) {
                let (bl, br) = (l.problems().len(), r.problems().len());
                l.process(&mut out.l);
                r.process(&mut out.r);
                let new: Vec<Problem> = l.problems()[bl..]
                    .iter()
                    .chain(r.problems()[br..].iter())
                    .cloned()
                    .collect();
                for p in new {
                    self.problems.push((id.clone(), p));
                }
            }
        }
        let mut program = buses.remove(&self.program_bus).unwrap_or_default();
        self.delay.process(&mut program.l, &mut program.r);
        Output {
            program,
            live: buses,
        }
    }
}
