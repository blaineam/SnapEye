//! Describing audio plugin chains (VST3 on desktop, AUv3 on Apple devices, none on Android) and
//! the interface a plugin host implements. There is no host here: scanning, loading and sandboxing
//! plugins in their own process is separate, platform-specific work. This module is what the host
//! plugs into, plus fakes so chain behaviour is tested without any real plugin.

use serde::{Deserialize, Serialize};
use studio_core::scene::Id;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginFormat {
    Vst3,
    Auv3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Windows,
    MacOs,
    Linux,
    Ios,
    Android,
    Web,
}

impl PluginFormat {
    /// Whether this platform can host the format at all (not whether any are installed).
    pub fn available_on(self, p: Platform) -> bool {
        match self {
            PluginFormat::Vst3 => {
                matches!(p, Platform::Windows | Platform::MacOs | Platform::Linux)
            }
            PluginFormat::Auv3 => matches!(p, Platform::MacOs | Platform::Ios),
        }
    }
}

/// The formats a platform can host, best first.
pub fn formats_for(p: Platform) -> Vec<PluginFormat> {
    [PluginFormat::Vst3, PluginFormat::Auv3]
        .into_iter()
        .filter(|f| f.available_on(p))
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginInfo {
    /// Stable across scans and machines where the vendor allows (a class id).
    pub id: Id,
    pub name: String,
    pub vendor: String,
    pub format: PluginFormat,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PluginError {
    #[error("plugin '{0}' is not installed")]
    Missing(String),
    #[error("plugin '{0}' failed to load: {1}")]
    LoadFailed(String, String),
    #[error("a plugin failed while processing: {0}")]
    Failed(String),
}

/// A loaded plugin working on one mono channel of 32-bit float audio.
pub trait PluginInstance: Send {
    /// Samples of delay the plugin adds (look-ahead limiters, linear-phase EQs).
    fn latency_samples(&self) -> u32;
    fn process(&mut self, block: &mut [f32]) -> Result<(), PluginError>;
    /// The plugin's own saved settings, if it can save them.
    fn save_state(&mut self) -> Option<Vec<u8>> {
        None
    }
    /// Restore settings saved by [`PluginInstance::save_state`].
    fn load_state(&mut self, _state: &[u8]) -> Result<(), PluginError> {
        Ok(())
    }
}

/// A plugin that works on both sides together (linked dynamics, one limiter gain), for buses.
pub trait StereoPluginInstance: Send {
    fn latency_samples(&self) -> u32;
    fn process(&mut self, l: &mut [f32], r: &mut [f32]) -> Result<(), PluginError>;
    fn save_state(&mut self) -> Option<Vec<u8>> {
        None
    }
    fn load_state(&mut self, _state: &[u8]) -> Result<(), PluginError> {
        Ok(())
    }
}

/// Finds and loads plugins. A real host runs plugins in a separate process so a crash cannot take
/// down the show; [`PluginHost::sandboxed`] says whether this one does.
pub trait PluginHost {
    fn scan(&mut self) -> Vec<PluginInfo>;
    fn load(
        &mut self,
        plugin: &str,
        sample_rate: u32,
    ) -> Result<Box<dyn PluginInstance>, PluginError>;
    fn sandboxed(&self) -> bool;
    /// A stereo version of the plugin, if the host has one. `None` means "use two mono
    /// instances" (what a VST3 plugin on a bus gets).
    fn load_stereo(
        &mut self,
        _plugin: &str,
        _sample_rate: u32,
    ) -> Option<Result<Box<dyn StereoPluginInstance>, PluginError>> {
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotSpec {
    pub plugin: Id,
    #[serde(default)]
    pub bypass: bool,
    /// The plugin's own saved settings, opaque to us (base64 from the host).
    #[serde(default)]
    pub state: Option<String>,
}

/// What is saved in a project: the order of plugins on a channel or bus.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChainSpec {
    pub slots: Vec<SlotSpec>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub slot: usize,
    pub error: PluginError,
}

pub fn encode_state(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

pub fn decode_state(s: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.decode(s).ok()
}

struct Slot {
    spec: SlotSpec,
    inst: Option<Box<dyn PluginInstance>>,
}

/// A chain in use. Slots whose plugin is missing or that fail are bypassed and reported, never
/// fatal: the show goes on with the sound unprocessed.
pub struct Chain {
    slots: Vec<Slot>,
    problems: Vec<Problem>,
}

impl Chain {
    pub fn build(spec: &ChainSpec, host: &mut dyn PluginHost, sample_rate: u32) -> Chain {
        let mut problems = vec![];
        let slots = spec
            .slots
            .iter()
            .enumerate()
            .map(|(i, s)| {
                // Bypassed slots are loaded too, so they can be switched on later without a rebuild.
                let inst = match host.load(&s.plugin, sample_rate) {
                    Ok(mut p) => {
                        if let Some(state) = s.state.as_deref().and_then(decode_state) {
                            if let Err(error) = p.load_state(&state) {
                                problems.push(Problem { slot: i, error });
                            }
                        }
                        Some(p)
                    }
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
        Chain { slots, problems }
    }

    /// The chain as it is now, with each plugin's settings saved into its slot, ready to put in
    /// a project file.
    pub fn save_spec(&mut self) -> ChainSpec {
        ChainSpec {
            slots: self
                .slots
                .iter_mut()
                .map(|s| {
                    let mut spec = s.spec.clone();
                    if let Some(bytes) = s.inst.as_mut().and_then(|p| p.save_state()) {
                        spec.state = Some(encode_state(&bytes));
                    }
                    spec
                })
                .collect(),
        }
    }

    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }

    /// Total delay of the plugins actually running.
    pub fn latency_samples(&self) -> u32 {
        self.slots
            .iter()
            .filter(|s| !s.spec.bypass)
            .filter_map(|s| s.inst.as_ref())
            .map(|p| p.latency_samples())
            .sum()
    }

    pub fn set_bypass(&mut self, slot: usize, bypass: bool) {
        if let Some(s) = self.slots.get_mut(slot) {
            s.spec.bypass = bypass;
        }
    }

    pub fn process(&mut self, block: &mut [f32]) {
        for (i, s) in self.slots.iter_mut().enumerate() {
            if s.spec.bypass {
                continue;
            }
            let Some(p) = s.inst.as_mut() else { continue };
            if let Err(error) = p.process(block) {
                // Take it out of the chain for good and say why.
                s.inst = None;
                self.problems.push(Problem { slot: i, error });
            }
        }
    }
}

/// Fakes for tests, here so other crates' tests can use them too.
pub mod fake {
    use super::*;

    /// A plugin that multiplies by a gain and reports a latency, delaying by that many samples.
    pub struct GainPlugin {
        gain: f32,
        latency: u32,
        line: crate::delay::DelayLine,
    }

    impl GainPlugin {
        pub fn new(gain: f32, latency: u32) -> Self {
            let mut line = crate::delay::DelayLine::new(latency as usize);
            line.set_delay(latency as usize);
            GainPlugin {
                gain,
                latency,
                line,
            }
        }
    }

    impl PluginInstance for GainPlugin {
        fn latency_samples(&self) -> u32 {
            self.latency
        }
        fn process(&mut self, block: &mut [f32]) -> Result<(), PluginError> {
            for s in block.iter_mut() {
                *s = self.line.process_sample(*s * self.gain);
            }
            Ok(())
        }
    }

    /// Fails on its `n`th call.
    pub struct CrashingPlugin {
        pub calls: u32,
        pub crash_on: u32,
    }

    impl PluginInstance for CrashingPlugin {
        fn latency_samples(&self) -> u32 {
            0
        }
        fn process(&mut self, block: &mut [f32]) -> Result<(), PluginError> {
            self.calls += 1;
            if self.calls == self.crash_on {
                return Err(PluginError::Failed("boom".into()));
            }
            block.iter_mut().for_each(|s| *s = 0.0);
            Ok(())
        }
    }

    /// Plugin ids are `gain:<g>:<latency>`, `crash`, or anything else (not installed).
    #[derive(Default)]
    pub struct FakeHost;

    impl PluginHost for FakeHost {
        fn scan(&mut self) -> Vec<PluginInfo> {
            vec![PluginInfo {
                id: "gain:0.5:0".into(),
                name: "Half".into(),
                vendor: "Test".into(),
                format: PluginFormat::Vst3,
            }]
        }
        fn load(
            &mut self,
            plugin: &str,
            _rate: u32,
        ) -> Result<Box<dyn PluginInstance>, PluginError> {
            let parts: Vec<&str> = plugin.split(':').collect();
            match parts.as_slice() {
                ["gain", g, l] => Ok(Box::new(GainPlugin::new(
                    g.parse().unwrap_or(1.0),
                    l.parse().unwrap_or(0),
                ))),
                ["crash"] => Ok(Box::new(CrashingPlugin {
                    calls: 0,
                    crash_on: 2,
                })),
                _ => Err(PluginError::Missing(plugin.into())),
            }
        }
        fn sandboxed(&self) -> bool {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::FakeHost;
    use super::*;

    fn spec(ids: &[(&str, bool)]) -> ChainSpec {
        ChainSpec {
            slots: ids
                .iter()
                .map(|(p, b)| SlotSpec {
                    plugin: (*p).into(),
                    bypass: *b,
                    state: None,
                })
                .collect(),
        }
    }

    #[test]
    fn formats_follow_the_platform() {
        assert_eq!(formats_for(Platform::Windows), [PluginFormat::Vst3]);
        assert_eq!(
            formats_for(Platform::MacOs),
            [PluginFormat::Vst3, PluginFormat::Auv3]
        );
        assert_eq!(formats_for(Platform::Ios), [PluginFormat::Auv3]);
        assert!(formats_for(Platform::Android).is_empty() && formats_for(Platform::Web).is_empty());
    }

    #[test]
    fn a_chain_runs_in_order_and_adds_up_latency() {
        let mut c = Chain::build(
            &spec(&[("gain:0.5:0", false), ("gain:0.5:2", false)]),
            &mut FakeHost,
            48_000,
        );
        assert_eq!(c.latency_samples(), 2);
        let mut b = [1.0, 1.0, 1.0, 1.0];
        c.process(&mut b);
        assert_eq!(b, [0.0, 0.0, 0.25, 0.25]);
        assert!(c.problems().is_empty());
    }

    #[test]
    fn bypass_skips_a_slot_and_its_latency() {
        let mut c = Chain::build(
            &spec(&[("gain:0.5:100", true), ("gain:0.5:0", false)]),
            &mut FakeHost,
            48_000,
        );
        assert_eq!(c.latency_samples(), 0);
        let mut b = [1.0];
        c.process(&mut b);
        assert_eq!(b, [0.5]);
    }

    #[test]
    fn a_missing_plugin_is_reported_and_the_sound_passes_through() {
        let mut c = Chain::build(
            &spec(&[("vendor:smart-eq", false), ("gain:0.5:0", false)]),
            &mut FakeHost,
            48_000,
        );
        assert_eq!(
            c.problems(),
            [Problem {
                slot: 0,
                error: PluginError::Missing("vendor:smart-eq".into())
            }]
        );
        let mut b = [1.0];
        c.process(&mut b);
        assert_eq!(b, [0.5]);
    }

    #[test]
    fn a_plugin_that_fails_is_dropped_from_the_chain() {
        let mut c = Chain::build(&spec(&[("crash", false)]), &mut FakeHost, 48_000);
        let mut b = [1.0];
        c.process(&mut b);
        assert_eq!(b, [0.0]);
        let mut b = [1.0];
        c.process(&mut b); // second call fails
        assert_eq!(b, [1.0], "the failed slot no longer touches the sound");
        assert_eq!(c.problems().len(), 1);
        let mut b = [1.0];
        c.process(&mut b);
        assert_eq!(b, [1.0]);
        assert_eq!(c.problems().len(), 1, "reported once");
    }

    #[test]
    fn specs_round_trip_through_json() {
        let s = spec(&[("a", false), ("b", true)]);
        let j = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<ChainSpec>(&j).unwrap(), s);
        assert!(
            !serde_json::from_str::<SlotSpec>(r#"{"plugin":"x"}"#)
                .unwrap()
                .bypass
        );
    }

    #[test]
    fn the_fake_host_scans() {
        assert_eq!(FakeHost.scan().len(), 1);
        assert!(!FakeHost.sandboxed());
    }
}
