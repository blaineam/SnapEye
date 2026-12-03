//! A chain for a bus: each slot is a stereo plugin if the host has one, otherwise two mono
//! instances (one per side). Same rules as the mono chain: a missing or failing plugin is bypassed
//! and reported, bypass takes a slot and its latency out, state saves into the chain spec.

use studio_audio::plugin::{
    decode_state, encode_state, ChainSpec, PluginError, PluginHost, PluginInstance, Problem,
    SlotSpec, StereoPluginInstance,
};

enum Inst {
    Stereo(Box<dyn StereoPluginInstance>),
    Pair(Box<dyn PluginInstance>, Box<dyn PluginInstance>),
}

struct Slot {
    spec: SlotSpec,
    inst: Option<Inst>,
}

pub struct StereoChain {
    slots: Vec<Slot>,
    problems: Vec<Problem>,
}

impl StereoChain {
    pub fn build(spec: &ChainSpec, host: &mut dyn PluginHost, rate: u32) -> StereoChain {
        let mut problems = vec![];
        let slots = spec
            .slots
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let state = s.state.as_deref().and_then(decode_state);
                let loaded = match host.load_stereo(&s.plugin, rate) {
                    Some(Ok(mut p)) => {
                        if let Some(st) = &state {
                            if let Err(e) = p.load_state(st) {
                                problems.push(Problem { slot: i, error: e });
                            }
                        }
                        Ok(Inst::Stereo(p))
                    }
                    Some(Err(e)) => Err(e),
                    None => host.load(&s.plugin, rate).and_then(|mut l| {
                        let r = host.load(&s.plugin, rate)?;
                        if let Some(st) = &state {
                            // Report a rejected state once, apply to both sides.
                            l.load_state(st)?;
                            let mut r = r;
                            r.load_state(st)?;
                            return Ok(Inst::Pair(l, r));
                        }
                        Ok(Inst::Pair(l, r))
                    }),
                };
                let inst = match loaded {
                    Ok(i) => Some(i),
                    Err(error) => {
                        problems.push(Problem { slot: i, error });
                        None
                    }
                };
                Slot {
                    spec: s.clone(),
                    inst,
                }
            })
            .collect();
        StereoChain { slots, problems }
    }

    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }

    pub fn latency_samples(&self) -> u32 {
        self.slots
            .iter()
            .filter(|s| !s.spec.bypass)
            .filter_map(|s| s.inst.as_ref())
            .map(|i| match i {
                Inst::Stereo(p) => p.latency_samples(),
                Inst::Pair(l, _) => l.latency_samples(),
            })
            .sum()
    }

    pub fn set_bypass(&mut self, slot: usize, bypass: bool) {
        if let Some(s) = self.slots.get_mut(slot) {
            s.spec.bypass = bypass;
        }
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        for (i, s) in self.slots.iter_mut().enumerate() {
            if s.spec.bypass {
                continue;
            }
            let Some(inst) = s.inst.as_mut() else {
                continue;
            };
            let res: Result<(), PluginError> = match inst {
                Inst::Stereo(p) => p.process(l, r),
                Inst::Pair(a, b) => a.process(l).and_then(|_| b.process(r)),
            };
            if let Err(error) = res {
                s.inst = None;
                self.problems.push(Problem { slot: i, error });
            }
        }
    }

    pub fn save_spec(&mut self) -> ChainSpec {
        ChainSpec {
            slots: self
                .slots
                .iter_mut()
                .map(|s| {
                    let mut spec = s.spec.clone();
                    let bytes = match s.inst.as_mut() {
                        Some(Inst::Stereo(p)) => p.save_state(),
                        Some(Inst::Pair(l, _)) => l.save_state(),
                        None => None,
                    };
                    if let Some(b) = bytes {
                        spec.state = Some(encode_state(&b));
                    }
                    spec
                })
                .collect(),
        }
    }
}
