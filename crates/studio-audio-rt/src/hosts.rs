//! Plugin hosts for built-in processors, and a way to put them in the same chain as VST3 plugins.
//!
//! A built-in processor (such as the self-tuning clean-up) implements
//! [`studio_audio::plugin::PluginInstance`] (mono blocks, a latency, `Send`) and is registered under
//! an id starting `builtin:`. A chain slot with that id then runs it exactly like a VST3 slot, with
//! bypass, latency compensation, saved state and "a failing slot is dropped and reported".

use std::collections::BTreeMap;

use studio_audio::plugin::{
    PluginError, PluginHost, PluginInfo, PluginInstance, StereoPluginInstance,
};

pub const BUILTIN_PREFIX: &str = "builtin:";

type StereoFactory = Box<dyn Fn(u32) -> Box<dyn StereoPluginInstance> + Send>;
type Factory = Box<dyn Fn(u32) -> Box<dyn PluginInstance> + Send>;

/// Built-in processors by id.
#[derive(Default)]
pub struct BuiltinHost {
    factories: BTreeMap<String, (String, Factory)>,
    stereo: BTreeMap<String, StereoFactory>,
}

impl BuiltinHost {
    /// Register `id` (must start with `builtin:`) with a display name and a constructor taking the
    /// sample rate.
    pub fn register(
        &mut self,
        id: &str,
        name: &str,
        make: impl Fn(u32) -> Box<dyn PluginInstance> + Send + 'static,
    ) {
        assert!(
            id.starts_with(BUILTIN_PREFIX),
            "built-in ids start with {BUILTIN_PREFIX}"
        );
        self.factories
            .insert(id.into(), (name.into(), Box::new(make)));
    }
}

impl BuiltinHost {
    /// Give `id` a stereo form for buses. The mono form (see [`BuiltinHost::register`]) is still
    /// used on inputs.
    pub fn register_stereo(
        &mut self,
        id: &str,
        make: impl Fn(u32) -> Box<dyn StereoPluginInstance> + Send + 'static,
    ) {
        self.stereo.insert(id.into(), Box::new(make));
    }
}

impl PluginHost for BuiltinHost {
    fn load_stereo(
        &mut self,
        plugin: &str,
        rate: u32,
    ) -> Option<Result<Box<dyn StereoPluginInstance>, PluginError>> {
        self.stereo.get(plugin).map(|make| Ok(make(rate)))
    }

    fn scan(&mut self) -> Vec<PluginInfo> {
        self.factories
            .iter()
            .map(|(id, (name, _))| PluginInfo {
                id: id.clone(),
                name: name.clone(),
                vendor: "SnapEye".into(),
                format: studio_audio::plugin::PluginFormat::Vst3,
            })
            .collect()
    }

    fn load(&mut self, plugin: &str, rate: u32) -> Result<Box<dyn PluginInstance>, PluginError> {
        match self.factories.get(plugin) {
            Some((_, make)) => Ok(make(rate)),
            None => Err(PluginError::Missing(plugin.into())),
        }
    }

    fn sandboxed(&self) -> bool {
        false
    }
}

/// Routes `builtin:` ids to the built-in host and everything else to another host (the VST3 one).
pub struct CompositeHost<'a> {
    pub builtin: &'a mut BuiltinHost,
    pub other: &'a mut dyn PluginHost,
}

impl PluginHost for CompositeHost<'_> {
    fn load_stereo(
        &mut self,
        plugin: &str,
        rate: u32,
    ) -> Option<Result<Box<dyn StereoPluginInstance>, PluginError>> {
        if plugin.starts_with(BUILTIN_PREFIX) {
            self.builtin.load_stereo(plugin, rate)
        } else {
            self.other.load_stereo(plugin, rate)
        }
    }

    fn scan(&mut self) -> Vec<PluginInfo> {
        let mut v = self.builtin.scan();
        v.extend(self.other.scan());
        v
    }

    fn load(&mut self, plugin: &str, rate: u32) -> Result<Box<dyn PluginInstance>, PluginError> {
        if plugin.starts_with(BUILTIN_PREFIX) {
            self.builtin.load(plugin, rate)
        } else {
            self.other.load(plugin, rate)
        }
    }

    fn sandboxed(&self) -> bool {
        false
    }
}
