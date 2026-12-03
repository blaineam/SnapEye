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
    /// The parameters that can be automated (normalised 0 to 1 values).
    fn parameters(&mut self) -> Vec<ParamInfo> {
        vec![]
    }
    /// The current normalised value of a parameter.
    fn param(&mut self, _id: u32) -> Option<f64> {
        None
    }
    /// Set a parameter; it takes effect from the next block processed.
    fn set_param(&mut self, _id: u32, _value: f64) -> Result<(), PluginError> {
        Ok(())
    }
    /// Show the plugin's own editor inside the native window `parent` (an `HWND`, `NSView` or X11
    /// window id as an integer). Returns the editor's size in pixels.
    fn open_editor(&mut self, _parent: u64) -> Result<(u32, u32), PluginError> {
        Err(PluginError::Failed("this plugin has no editor".into()))
    }
    fn close_editor(&mut self) {}
    /// A size the open editor asked for (a plug-in resizing its own window); the host resizes
    /// the window and answers with [`PluginInstance::editor_resized`].
    fn editor_resize_request(&mut self) -> Option<(u32, u32)> {
        None
    }
    /// The size the editor's window now has.
    fn editor_resized(&mut self, _width: u32, _height: u32) {}
    /// For an editor that lives in a window of the plug-in host's own (see `open_editor` with
    /// `u64::MAX` as the parent): show or hide it and place its top-left corner on screen.
    fn set_editor_window(&mut self, _visible: bool, _x: i32, _y: i32) {}
}

/// One automatable parameter of a plugin.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamInfo {
    pub id: u32,
    pub name: String,
    /// Default normalised value.
    pub default: f64,
    /// 0 for a continuous parameter, else the number of steps (1 is a switch).
    pub steps: u32,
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
    /// Samples processed so far: the timeline automation is recorded and replayed on.
    clock: u64,
    recording: Option<Automation>,
    playing: Option<(Automation, u64, usize)>,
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
        Chain {
            slots,
            problems,
            clock: 0,
            recording: None,
            playing: None,
        }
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

    /// The parameters a slot's plugin offers.
    pub fn parameters(&mut self, slot: usize) -> Vec<ParamInfo> {
        self.slots
            .get_mut(slot)
            .and_then(|s| s.inst.as_mut())
            .map(|p| p.parameters())
            .unwrap_or_default()
    }

    pub fn param(&mut self, slot: usize, id: u32) -> Option<f64> {
        self.slots.get_mut(slot)?.inst.as_mut()?.param(id)
    }

    /// Move a parameter now (a knob turned). If automation is being recorded, the move is
    /// recorded at the current position on the timeline.
    pub fn set_param(&mut self, slot: usize, id: u32, value: f64) {
        self.apply_param(slot, id, value);
        if let Some(r) = &mut self.recording {
            r.points.push(AutomationPoint {
                at: self.clock,
                slot,
                param: id,
                value,
            });
        }
    }

    fn apply_param(&mut self, slot: usize, id: u32, value: f64) {
        let Some(s) = self.slots.get_mut(slot) else {
            return;
        };
        let Some(p) = s.inst.as_mut() else { return };
        if let Err(error) = p.set_param(id, value) {
            s.inst = None;
            self.problems.push(Problem { slot, error });
        }
    }

    /// Start recording parameter moves against the chain's timeline (restarting it at zero).
    pub fn start_automation_recording(&mut self) {
        self.clock = 0;
        self.recording = Some(Automation::default());
    }

    pub fn stop_automation_recording(&mut self) -> Automation {
        self.recording.take().unwrap_or_default()
    }

    /// Replay `automation` from the start of its timeline, from the current sample onward.
    pub fn play_automation(&mut self, automation: Automation) {
        let mut a = automation;
        a.points.sort_by_key(|p| p.at);
        self.playing = Some((a, self.clock, 0));
    }

    pub fn stop_automation_playback(&mut self) {
        self.playing = None;
    }

    pub fn open_editor(&mut self, slot: usize, parent: u64) -> Result<(u32, u32), PluginError> {
        match self.slots.get_mut(slot).and_then(|s| s.inst.as_mut()) {
            Some(p) => p.open_editor(parent),
            None => Err(PluginError::Failed("no plugin in that slot".into())),
        }
    }

    pub fn editor_resize_request(&mut self, slot: usize) -> Option<(u32, u32)> {
        self.slots
            .get_mut(slot)?
            .inst
            .as_mut()?
            .editor_resize_request()
    }

    pub fn editor_resized(&mut self, slot: usize, width: u32, height: u32) {
        if let Some(p) = self.slots.get_mut(slot).and_then(|s| s.inst.as_mut()) {
            p.editor_resized(width, height);
        }
    }

    pub fn set_editor_window(&mut self, slot: usize, visible: bool, x: i32, y: i32) {
        if let Some(p) = self.slots.get_mut(slot).and_then(|s| s.inst.as_mut()) {
            p.set_editor_window(visible, x, y);
        }
    }

    pub fn close_editor(&mut self, slot: usize) {
        if let Some(p) = self.slots.get_mut(slot).and_then(|s| s.inst.as_mut()) {
            p.close_editor();
        }
    }

    pub fn process(&mut self, block: &mut [f32]) {
        let n = block.len();
        let mut at = 0usize;
        while at < n {
            // Replayed automation: apply what is due, and cut the block at the next change so
            // it lands on its exact sample.
            let mut end = n;
            if let Some((a, origin, next)) = self.playing.take() {
                let now = self.clock + at as u64;
                let mut next = next;
                let mut due = vec![];
                while let Some(p) = a.points.get(next) {
                    if origin + p.at <= now {
                        due.push(*p);
                        next += 1;
                    } else {
                        end = end.min((origin + p.at - self.clock) as usize);
                        break;
                    }
                }
                self.playing = Some((a, origin, next));
                for p in due {
                    self.apply_param(p.slot, p.param, p.value);
                }
            }
            let end = end.max(at + 1).min(n);
            self.run_slots(&mut block[at..end]);
            at = end;
        }
        self.clock += n as u64;
    }

    fn run_slots(&mut self, block: &mut [f32]) {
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

/// A recorded set of parameter moves on a chain's timeline: replayed sample-exactly.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Automation {
    pub points: Vec<AutomationPoint>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AutomationPoint {
    /// Samples from the start of the timeline.
    pub at: u64,
    pub slot: usize,
    pub param: u32,
    pub value: f64,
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
        fn parameters(&mut self) -> Vec<ParamInfo> {
            vec![ParamInfo {
                id: 0,
                name: "Gain".into(),
                default: 0.5,
                steps: 0,
            }]
        }
        fn param(&mut self, id: u32) -> Option<f64> {
            (id == 0).then_some(self.gain as f64 / 2.0)
        }
        fn set_param(&mut self, id: u32, value: f64) -> Result<(), PluginError> {
            if id == 0 {
                self.gain = value as f32 * 2.0;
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

    fn one_gain_chain() -> Chain {
        Chain::build(&spec(&[("gain:1:0", false)]), &mut FakeHost, 8000)
    }

    #[test]
    fn a_parameter_move_applies_to_the_next_block() {
        let mut c = one_gain_chain();
        assert_eq!(c.parameters(0)[0].name, "Gain");
        assert_eq!(c.param(0, 0), Some(0.5));
        c.set_param(0, 0, 1.0); // gain 2
        let mut b = vec![1.0f32; 4];
        c.process(&mut b);
        assert_eq!(b, [2.0; 4]);
    }

    #[test]
    fn recorded_moves_replay_on_the_exact_sample_whatever_the_block_size() {
        // record: turn the gain to 0 at sample 130 and to 1.0 (x2) at sample 300
        let mut c = one_gain_chain();
        c.start_automation_recording();
        let mut out = vec![];
        for n in 0..4 {
            let mut b = vec![1.0f32; 100];
            if n == 1 {
                // the control thread moves the knob between blocks: lands at the block start
                c.set_param(0, 0, 0.0);
            }
            if n == 3 {
                c.set_param(0, 0, 1.0);
            }
            c.process(&mut b);
            out.extend(b);
        }
        let a = c.stop_automation_recording();
        assert_eq!(
            a.points.iter().map(|p| (p.at, p.value)).collect::<Vec<_>>(),
            [(100, 0.0), (300, 1.0)]
        );
        // replay on a fresh chain with awkward block sizes: identical output sample for sample
        for sizes in [
            vec![400usize],
            vec![1; 400],
            vec![64, 36, 7, 293],
            vec![150, 150, 100],
        ] {
            let mut p = one_gain_chain();
            p.play_automation(a.clone());
            let mut got = vec![];
            for n in sizes {
                let mut b = vec![1.0f32; n];
                p.process(&mut b);
                got.extend(b);
            }
            assert_eq!(got, out);
        }
        assert_eq!(out[99], 1.0);
        assert_eq!(out[100], 0.0);
        assert_eq!(out[299], 0.0);
        assert_eq!(out[300], 2.0);
    }

    #[test]
    fn automation_survives_a_round_trip_through_json() {
        let a = Automation {
            points: vec![AutomationPoint {
                at: 5,
                slot: 1,
                param: 7,
                value: 0.25,
            }],
        };
        let j = serde_json::to_string(&a).unwrap();
        assert_eq!(serde_json::from_str::<Automation>(&j).unwrap(), a);
    }
}
